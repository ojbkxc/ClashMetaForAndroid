#!/usr/bin/env bash
# Explicit owner-authorized replacement of the one verified stable release.
# No generic deletion path. The workflow verifies the signed APK before backup.
set -Eeuo pipefail
[[ "${GITHUB_REPOSITORY:-}" == ojbkxc/ClashMetaForAndroid ]]
[[ "${TAG:-}" == v2.0.3 && "${CODE:-}" == 200043 ]]
repo="repos/$GITHUB_REPOSITORY"
target=$(git rev-parse HEAD)
[[ "$target" == "$GITHUB_SHA" ]]
old=fc9658bbd80443c0369d100598ebe7ee5e3e95ed
old_id=501851805
old_hash=daaa585cc8e6ee8358d4dcb15372603b7c2bd656528db203c6d49dc944bd4fbe
old_sidecar=8a58e307049bf57879484577b43489c76118c38e4f755e81dcdd31390f0d6c70
apk="cmfa-$TAG-alpha-arm64-v8a.apk"
backup="release-backup/$TAG"
assert_main() { [[ "$(gh api "$repo/commits/main" --jq .sha)" == "$target" ]]; }
ref_sha() { git ls-remote origin "refs/tags/$1" | awk '{print $1}'; }
assert_absent_tag() {
    local sha
    sha=$(ref_sha "$1") || return 1
    [[ -z "$sha" ]]
}
release_set() { gh api --paginate --slurp "$repo/releases?per_page=100" | jq -e 'add'; }
identity() { jq -S '{id,name,tag_name,target_commitish,body,draft,prerelease,assets: [.assets[] | {id,name,digest,size}] | sort_by(.id)}' "$1"; }
old_metadata() {
    local out=$1 expected_id=$2
    gh api "$repo/releases/$expected_id" > "$out"
    jq -e --argjson id "$expected_id" --arg tag "$TAG" --arg apk "$apk" --arg old "$old" \
      --arg hash "sha256:$old_hash" --arg sidecar "sha256:$old_sidecar" \
      '.id == $id and .tag_name == $tag and .target_commitish == $old and
       (.draft == false) and (.prerelease == false) and (.assets | length == 2) and
       (.body | contains("<!-- android-version-code: 200042 -->")) and
       any(.assets[]; .name == $apk and .digest == $hash and .state == "uploaded") and
       any(.assets[]; .name == ($apk + ".sha256") and .digest == $sidecar and .state == "uploaded")' "$out"
}
assert_original_set() {
    assert_main
    [[ "$(ref_sha "$TAG")" == "$old" ]]
    assert_absent_tag v2.0.4
    [[ "$(gh api "$repo/releases/latest" --jq .id)" == "$old_id" ]]
    release_set | jq -e --argjson id "$old_id" \
       'length == 1 and .[0].id == $id and (.[0].draft == false) and (.[0].prerelease == false)'
}
assert_backup_unchanged() {
    old_metadata old-current.json "$old_id"
    identity old-current.json > old-current-identity.json
    cmp "$backup/identity.json" old-current-identity.json
    verify_backup
}
verify_backup() {
    (
      cd "$backup"
      printf '%s  %s\n%s  %s\n' "$old_hash" "$apk" "$old_sidecar" "$apk.sha256" | sha256sum -c - &&
      sha256sum -c "$apk.sha256"
    )
}
if [[ "${1:-}" == backup ]]; then
    assert_original_set
    git merge-base --is-ancestor "$old" "$target"
    mkdir -p "$backup"
    old_metadata "$backup/metadata.json" "$old_id"
    gh release download "$TAG" --dir "$backup" --pattern "$apk" --pattern "$apk.sha256"
    verify_backup
    jq -r .body "$backup/metadata.json" > "$backup/notes.md"
    identity "$backup/metadata.json" > "$backup/identity.json"
    assert_original_set
    assert_backup_unchanged
    exit 0
fi
[[ "${1:-}" == publish ]]
assert_original_set
assert_backup_unchanged
[[ "$(find dist -maxdepth 1 -type f | wc -l)" == 2 ]]
[[ -f "dist/$apk" && -f "dist/$apk.sha256" ]]
(cd dist && sha256sum -c "$apk.sha256")
cat > notes.md <<'NOTES'
<!-- android-version-code: 200043 -->

## 蓝星网络 v2.0.3
Android ARM64 · com.lxseek.alpha · 200043

- 订阅自动识别并本地转换：Clash YAML/JSON、Base64/明文节点列表，常见 sing-box、Xray/V2Ray、SIP008/Outline、Surge、Quantumult X、Loon 节点导出，以及更多客户端分享订阅链接。不转发给在线转换服务；无法等价转换的高级设置明确拒绝。
- 修复正式包 R8 优化导致分流策略序列化器缺失、首次保存失败的问题；新增正式 APK 字节码回归验收。
- 规则模式下，代理页地区筛选最右侧新增固定「分流」入口，打开独立全屏分流管理页面；全局模式隐藏，删除更多菜单重复入口。
- 分流管理直接编辑内置 92 项服务，清洁配置直接显示常用服务；已有配置保留已设置视图，筛选和搜索选项。
- 分流可添加、修改、单项恢复默认，或经二次确认恢复当前订阅全部默认；保存后回读验证，区分已保存、已载入及失败阶段。
- 新增最多 32 个自定义精确网站域名，可单项编辑或清除；不扩大内置域名范围，订阅原有优先规则保持不变，仅在规则模式生效。
- 保留上版首页、订阅、地区筛选、节点卡片、日志与移动连接稳定性优化。
- 签名与前版一致，支持覆盖安装；完整 Android ARM64 构建及签名校验。
NOTES

draft="staged-$GITHUB_RUN_ID-$GITHUB_RUN_ATTEMPT"
assert_absent_tag "$draft"
phase=stage
id=""
# Rollback only against the exact owned draft and tag lease. Never infer 404
# from API failure, or delete unknown releases. Retain backup for manual recovery
# when GitHub is unavailable, cancellation is hard-killed, or ownership changed.
recover() {
    local rc=$?
    trap - EXIT
    (( rc != 0 )) || exit 0
    set +e
    local releases ref staged_ref restored
    if [[ -z "$id" ]]; then
        echo '::error::Staging interrupted before release ID was confirmed; old release not intentionally changed.'
        exit "$rc"
    fi
    releases=$(release_set) || exit "$rc"
    ref=$(ref_sha "$TAG") || exit "$rc"
    staged_ref=$(ref_sha "$draft") || exit "$rc"
    if ! jq -e --argjson id "$id" --argjson old "$old_id" --arg draft "$draft" --arg tag "$TAG" --arg target "$target" \
      'all(.[]; (.id == $old and .tag_name == $tag) or
                (.id == $id and (.tag_name == $draft or .tag_name == $tag) and .target_commitish == $target))' \
      <<< "$releases" >/dev/null; then
        echo '::error::Release ownership changed; stopped automatic recovery.'
        exit "$rc"
    fi
    [[ "$ref" == "$old" || "$ref" == "$target" ]] || exit "$rc"
    [[ -z "$staged_ref" || "$staged_ref" == "$target" ]] || exit "$rc"
    if jq -e --argjson id "$old_id" 'any(.[]; .id == $id)' <<< "$releases" >/dev/null; then
        # The old release still exists. Do not modify it.
        [[ "$ref" == "$old" ]] || exit "$rc"
    elif [[ "$phase" == replace ]]; then
        verify_backup || exit "$rc"
        if [[ "$ref" == "$target" ]]; then
            git push --force-with-lease="refs/tags/$TAG:$target" origin "$old:refs/tags/$TAG" || exit "$rc"
        fi
    else
        exit "$rc"
    fi
    if jq -e --argjson id "$id" 'any(.[]; .id == $id)' <<< "$releases" >/dev/null; then
        gh api --method DELETE "$repo/releases/$id" --silent || exit "$rc"
    fi
    if [[ -n "$staged_ref" ]]; then
        git push --force-with-lease="refs/tags/$draft:$target" origin ":refs/tags/$draft" || exit "$rc"
    fi
    if ! jq -e --argjson id "$old_id" 'any(.[]; .id == $id)' <<< "$releases" >/dev/null; then
        [[ "$(ref_sha "$TAG")" == "$old" ]] || exit "$rc"
        gh release create "$TAG" "$backup/$apk" "$backup/$apk.sha256" --verify-tag --target "$old" --latest \
          --title "$(jq -r .name "$backup/metadata.json")" --notes-file "$backup/notes.md" || exit "$rc"
        restored=$(gh api "$repo/releases/tags/$TAG" --jq .id) || exit "$rc"
        old_metadata restored.json "$restored" || exit "$rc"
        [[ "$(gh api "$repo/releases/latest" --jq .id)" == "$restored" ]] || exit "$rc"
        release_set | jq -e --argjson id "$restored" 'length == 1 and .[0].id == $id' || exit "$rc"
        echo '::warning::Old verified build restored after replacement failure.'
    fi
    exit "$rc"
}
trap recover EXIT
gh release create "$draft" "dist/$apk" "dist/$apk.sha256" --draft --target "$target" --title "蓝星网络 $TAG" --notes-file notes.md
id=$(release_set | jq -er --arg draft "$draft" 'map(select(.draft and .tag_name == $draft)) | if length == 1 then .[0].id else error("ambiguous draft") end')
[[ "$id" =~ ^[0-9]+$ && "$id" != "$old_id" ]]
new_metadata() {
    local out=$1 tag=$2 is_draft=$3
    gh api "$repo/releases/$id" > "$out"
    jq -e --argjson id "$id" --arg tag "$tag" --arg target "$target" --arg apk "$apk" --argjson draft "$is_draft" \
       '.id == $id and .draft == $draft and (.prerelease == false) and .tag_name == $tag and
        .target_commitish == $target and (.body | contains("<!-- android-version-code: 200043 -->")) and
        (.assets | length == 2) and
        any(.assets[]; .name == $apk and .state == "uploaded") and
        any(.assets[]; .name == ($apk + ".sha256") and .state == "uploaded")' "$out"
    jq -r '.assets[] | (.digest | ltrimstr("sha256:")) + "  dist/" + .name' "$out" | sha256sum -c -
}
new_metadata staged.json "$draft" true
assert_main
assert_backup_unchanged
[[ "$(ref_sha "$TAG")" == "$old" ]]
assert_absent_tag v2.0.4
[[ "$(gh api "$repo/releases/latest" --jq .id)" == "$old_id" ]]
release_set | jq -e --argjson id "$id" --argjson old "$old_id" \
  'length == 2 and (map(.id) | sort) == ([$id,$old] | sort) and ([.[] | select(.draft) | .id] == [$id])'
# Only now can the old public release be retired. Move its tag with a single
# compare-and-swap push instead of a delete+create window.
phase=replace
gh api --method DELETE "$repo/releases/$old_id" --silent
git push --force-with-lease="refs/tags/$TAG:$old" origin "$target:refs/tags/$TAG"
gh api --method PATCH "$repo/releases/$id" -f tag_name="$TAG" -f target_commitish="$target" \
  -F draft=false -F prerelease=false -f make_latest=true --jq .html_url
[[ "$(gh api "$repo/releases/latest" --jq .id)" == "$id" ]]
[[ "$(ref_sha "$TAG")" == "$target" ]]
new_metadata published.json "$TAG" false
gh release download "$TAG" --dir published --pattern "$apk" --pattern "$apk.sha256"
(cd published && sha256sum -c "$apk.sha256")
cmp "published/$apk" "dist/$apk"
cmp "published/$apk.sha256" "dist/$apk.sha256"
staged_ref=$(ref_sha "$draft")
if [[ -n "$staged_ref" ]]; then
    [[ "$staged_ref" == "$target" ]]
    git push --force-with-lease="refs/tags/$draft:$target" origin ":refs/tags/$draft"
fi
assert_absent_tag v2.0.4
assert_absent_tag "$draft"
release_set | jq -e --argjson id "$id" --arg tag "$TAG" \
  'length == 1 and .[0].id == $id and .[0].tag_name == $tag and (.[0].draft == false) and (.[0].prerelease == false)'
trap - EXIT
