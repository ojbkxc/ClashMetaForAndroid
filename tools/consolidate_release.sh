#!/usr/bin/env bash
# Explicit owner-authorized release consolidation only. No generic deletion mode.
set -Eeuo pipefail
[[ "${GITHUB_REPOSITORY:-}" == ojbkxc/ClashMetaForAndroid ]]
[[ "${TAG:-}" == v2.0.3 && "${CODE:-}" == 200033 ]]
repo="repos/$GITHUB_REPOSITORY"
target=$(git rev-parse HEAD)
[[ "$target" == "$GITHUB_SHA" ]]
old3=d46581679109d85f93a2f69c4262d83ccf8f8fb6
old4=586a0122d9eefd3db0de0f95df5b621efc6d463a
id3=500056940
id4=500065563
backup=release-backup
expected_version() { if [[ "$1" == v2.0.3 ]]; then echo 200031; else echo 200032; fi; }
expected_sha() { if [[ "$1" == v2.0.3 ]]; then echo "$old3"; else echo "$old4"; fi; }
expected_id() { if [[ "$1" == v2.0.3 ]]; then echo "$id3"; else echo "$id4"; fi; }
expected_apk() {
    if [[ "$1" == v2.0.3 ]]; then echo 99ad757fa183083f76b049c7cbda0bd5aea82901bf7f3a56ca9224c184214939
    else echo 7dc3cc6ec127db65d396584e51c96d9227e532ada6f800f756be27f4ac2daa8c; fi
}
expected_sidecar() {
    if [[ "$1" == v2.0.3 ]]; then echo baf6a66c05266ea27b148924891d4a40125a64968b047ed1d2a3ba5f4da9a2ac
    else echo 39d6f9209aa29511071674d85d1f0e330e8d3ded172101cc1fed18b9a7c1f41e; fi
}
assert_main() { [[ "$(gh api "$repo/commits/main" --jq .sha)" == "$target" ]]; }
ref_sha() { git ls-remote origin "refs/tags/$1" | awk '{print $1}'; }
identity() { jq -S '{id,name,tag_name,target_commitish,body,draft,prerelease,assets: [.assets[] | {id,name,digest,size}] | sort_by(.id)}' "$1"; }
assert_release() {
    local tag=$1 out=$2 id apk
    id=$(expected_id "$tag")
    apk="cmfa-$tag-alpha-arm64-v8a.apk"
    [[ "$(ref_sha "$tag")" == "$(expected_sha "$tag")" ]]
    [[ "$(gh api "$repo/releases/tags/$tag" --jq .id)" == "$id" ]]
    gh api "$repo/releases/$id" > "$out"
    jq -e --arg tag "$tag" --arg marker "<!-- android-version-code: $(expected_version "$tag") -->" \
      --arg apk "$apk" --arg hash "sha256:$(expected_apk "$tag")" \
      --arg sidecar "sha256:$(expected_sidecar "$tag")" \
      '(.tag_name == $tag) and (.draft == false) and (.prerelease == false) and (.assets | length == 2)
       and (.body | contains($marker))
       and any(.assets[]; .name == $apk and .digest == $hash and .state == "uploaded")
       and any(.assets[]; .name == ($apk + ".sha256") and .digest == $sidecar and .state == "uploaded")' "$out"
}
assert_original_set() {
    assert_main
    [[ "$(gh api "$repo/releases/latest" --jq .id)" == "$id4" ]]
    gh api --paginate --slurp "$repo/releases?per_page=100" | jq -e --argjson id3 "$id3" --argjson id4 "$id4" \
      'add | length == 2 and (map(.id) | sort) == ([$id3,$id4] | sort) and
       all(.[]; .draft == false and .prerelease == false)'
}
backup_one() {
    local tag=$1 dir="$backup/$1"
    mkdir -p "$dir"
    assert_release "$tag" "$dir/metadata.json"
    gh release download "$tag" --dir "$dir"
    (cd "$dir" && jq -r '.assets[] | (.digest | ltrimstr("sha256:")) + "  " + .name' metadata.json | sha256sum -c -
     sha256sum -c *.sha256)
    jq -r .body "$dir/metadata.json" > "$dir/notes.md"
    identity "$dir/metadata.json" > "$dir/identity.json"
}
assert_backup_unchanged() {
    local tag=$1
    assert_release "$tag" "$tag-current.json"
    identity "$tag-current.json" > "$tag-current-identity.json"
    cmp "$backup/$tag/identity.json" "$tag-current-identity.json"
}
if [[ "${1:-}" == backup ]]; then
    assert_original_set
    git merge-base --is-ancestor "$old3" "$target"
    git merge-base --is-ancestor "$old4" "$target"
    backup_one v2.0.3
    backup_one v2.0.4
    assert_original_set
    exit 0
fi
[[ "${1:-}" == publish ]]
assert_original_set
assert_backup_unchanged v2.0.3
assert_backup_unchanged v2.0.4
(cd dist && sha256sum -c *.sha256)
cat > notes.md <<'NOTES'
<!-- android-version-code: 200033 -->

## 蓝星网络 v2.0.3
Android ARM64 · com.lxseek.alpha · 200033

- 更新弹窗切回主线程；真实线路或网络变化后重新检查，避免旧路径请求。
- 诊断日志增加安装及目标版本、更新判定、网络超时类型、真正服务异常堆栈。
- 日志菜单支持清空全部已保存的应用、核心、订阅、异常记录，之后继续记录。
- 添加订阅界面采用内嵌粘贴和清晰导入操作；已知 CDN 按可信面板名称显示。
- 首页不将订阅流量提示误显示为节点。
- 保留之前的网络稳定性、分流、测速、首页和订阅优化。

签名与前版一致。旧 v2.0.4（200032）需手动覆盖安装一次，无需卸载。
NOTES
draft="staged-$GITHUB_RUN_ID-$GITHUB_RUN_ATTEMPT"
[[ -z "$(ref_sha "$draft")" ]]
gh release create "$draft" dist/* --draft --target "$target" --title "蓝星网络 $TAG" --notes-file notes.md
id=$(gh api --paginate --slurp "$repo/releases?per_page=100" | jq -er --arg draft "$draft" \
  'add | map(select(.draft and .tag_name == $draft)) | if length == 1 then .[0].id else error("ambiguous draft") end')
[[ "$id" =~ ^[0-9]+$ && "$id" != "$id3" && "$id" != "$id4" ]]
cleanup_unpublished_draft() {
    local rc=$?
    trap - ERR
    set +e
    if gh api "$repo/releases/$id" | jq -e --arg draft "$draft" '.draft and .tag_name == $draft' >/dev/null; then
        gh api --method DELETE "$repo/releases/$id" >/dev/null || true
    fi
    exit "$rc"
}
trap cleanup_unpublished_draft ERR
gh api "$repo/releases/$id" > staged.json
jq -e --arg draft "$draft" --arg target "$target" \
  '.draft and .tag_name == $draft and .target_commitish == $target and
   (.body | contains("<!-- android-version-code: 200033 -->")) and
   (.assets | length == 2) and all(.assets[]; .state == "uploaded")' staged.json
jq -r '.assets[] | (.digest | ltrimstr("sha256:")) + "  dist/" + .name' staged.json | sha256sum -c -

# v2.0.4 remains publicly available until a new v2.0.3 downloads and verifies.
rollback() {
    local rc=$?
    trap - ERR
    set +e
    local current ref
    current=$(gh api "$repo/releases/tags/v2.0.3" --jq .id 2>/dev/null)
    ref=$(ref_sha v2.0.3)
    # Do not touch anyone else's newly published release or tag.
    if [[ -n "$current" && "$current" != "$id" && "$current" != "$id3" ]]; then exit "$rc"; fi
    if [[ -n "$ref" && "$ref" != "$target" && "$ref" != "$old3" ]]; then exit "$rc"; fi
    if [[ "$current" == "$id" || "$current" == "$id3" || -z "$current" ]]; then
        gh api --method DELETE "$repo/releases/$id" >/dev/null 2>&1 || true
    fi
    if [[ "$current" != "$id3" ]]; then
        if [[ "$ref" == "$target" ]]; then
            git push --force-with-lease="refs/tags/v2.0.3:$target" origin :refs/tags/v2.0.3 || exit "$rc"
        fi
        if [[ "$(ref_sha v2.0.3)" == "" ]]; then
            gh api --method POST "$repo/git/refs" -f ref=refs/tags/v2.0.3 -f sha="$old3" --silent || exit "$rc"
        fi
        gh release create v2.0.3 "$backup/v2.0.3/"*.apk "$backup/v2.0.3/"*.sha256 \
          --target "$old3" --latest=false --title "$(jq -r .name "$backup/v2.0.3/metadata.json")" \
          --notes-file "$backup/v2.0.3/notes.md" || true
    fi
    if [[ "$(gh api "$repo/releases/tags/v2.0.4" --jq .id 2>/dev/null)" == "$id4" ]]; then
        gh api --method PATCH "$repo/releases/$id4" -f make_latest=true --silent || true
    fi
    exit "$rc"
}
assert_main
assert_backup_unchanged v2.0.3
assert_backup_unchanged v2.0.4
[[ "$(gh api "$repo/releases/latest" --jq .id)" == "$id4" ]]
gh api --paginate --slurp "$repo/releases?per_page=100" | jq -e --argjson id "$id" --argjson i3 "$id3" --argjson i4 "$id4" \
  'add | length == 3 and (map(.id) | sort) == ([$id,$i3,$i4] | sort) and
   ([.[] | select(.draft) | .id] == [$id])'

trap rollback ERR
gh api --method DELETE "$repo/releases/$id3"
git push --force-with-lease="refs/tags/v2.0.3:$old3" origin :refs/tags/v2.0.3
gh api --method POST "$repo/git/refs" -f ref=refs/tags/v2.0.3 -f sha="$target" --silent
gh api --method PATCH "$repo/releases/$id" -f tag_name=v2.0.3 -f target_commitish="$target" \
  -F draft=false -F prerelease=false -f make_latest=true --jq .html_url
[[ "$(gh api "$repo/releases/latest" --jq .id)" == "$id" ]]
[[ "$(ref_sha v2.0.3)" == "$target" ]]
gh release download v2.0.3 --dir published
(cd published && sha256sum -c *.sha256)
cmp published/*.apk dist/*.apk
cmp published/*.sha256 dist/*.sha256
# New release is verified. Only now retire the verified old v2.0.4.
trap - ERR
assert_main
assert_backup_unchanged v2.0.4
[[ "$(gh api "$repo/releases/latest" --jq .id)" == "$id" ]]
gh api --method DELETE "$repo/releases/$id4"
git push --force-with-lease="refs/tags/v2.0.4:$old4" origin :refs/tags/v2.0.4
staged_ref=$(ref_sha "$draft")
if [[ -n "$staged_ref" ]]; then
    [[ "$staged_ref" == "$target" ]]
    git push --force-with-lease="refs/tags/$draft:$target" origin ":refs/tags/$draft"
fi
[[ -z "$(ref_sha v2.0.4)" ]]
[[ "$(ref_sha v2.0.3)" == "$target" ]]
[[ "$(gh api "$repo/releases/latest" --jq .id)" == "$id" ]]
gh api --paginate --slurp "$repo/releases?per_page=100" | jq -e --argjson id "$id" \
  'add | length == 1 and .[0].id == $id and .[0].tag_name == "v2.0.3" and (.[0].draft == false) and (.[0].prerelease == false)'
git ls-remote --tags origin
