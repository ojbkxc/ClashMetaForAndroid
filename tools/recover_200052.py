"""Resume the single owned draft. No publication, overwrite or deletion."""
import hashlib
import json
import tempfile
from pathlib import Path
from zipfile import ZipFile

import publish_dual_release as android
import release_asset_roles as roles

DRAFT = 507503980
TEMP_TAG = 'untagged-122b5609f598c1c2d5f4'
PLAN = '5369934c3f9233295ab18016b01f8b15526cf0c84c151542e1fbe9609281e52c'
PINS = {
    18459373933: '55138dd1e7b1d5cf829bebbb99ae97d82c7f899502ed0d00597eaa3be473ea4f',
    18459448634: '925756e405a8e5cdf38cff91aceed69f5c92dec7d98d0aee108aeabc73098c0c',
    18459737802: '27de94a27646473e31b0c0878081c48d0bd50c7675777b767fd177aab45e080d',
    18460117373: '68169b90ba256fb3fb19cce6913ab48ca3ba8f4b19c7e6da32570729ccfc983d',
    18460388026: 'cb10141e560e672fadb663179cd39ee326c8cdbe2dae311df8b807db2bb0602c',
    18460476068: '3ad403fcdb106e7e861080ac36a549ff5d7b19ebafac57b3db7cfc4cc33b130f',
    18460672934: '4215052fba237a9f2ccdb37f18c4413758f286e14c740708da7608baf9da8fbb',
    18460853519: 'fa3bd3140fe1c00a13b94ef6cdeef41978bc718bd588919f380518bbb4f5407f',
    18461171380: 'a9c798747a3fdba29307d3a75fbaa0241ce03543a6e0ad25d1ca2ab482857587',
}
need = roles.need


def state(api, plan):
    need(api.main_sha() == api.source and api.tag_sha('v2.0.4') is None, 'source/tag changed')
    rows = api.api("releases?per_page=2")
    need(len(rows) == 1, 'release count differs')
    r = rows[0]
    need(r['id'] == DRAFT and r['draft'] is True and r['prerelease'] is False
         and r['target_commitish'] == plan['source'] and r['tag_name'] == plan['tag']
         and r['name'] == plan['title'] and r['body'] == plan['body']
         and r['html_url'] == f'https://github.com/{android.REPO}/releases/tag/{TEMP_TAG}',
         'draft changed')
    rows = roles.asset_inventory(r['assets'], TEMP_TAG, set(plan['candidate']), complete=False)
    need(rows['SHA256SUMS.txt'].id == 989094730, 'initial asset changed')
    for name, a in rows.items():
        need(plan['candidate'][name] == dict(size=a.size, digest=a.digest), 'asset changed')
    return rows


def recover(root):
    api = android.GitHubClient(android.require_ci_main())
    for ident, digest in PINS.items():
        with (root / str(ident)).open('xb') as out:
            android.run('gh', 'api', f'{api.repo}/actions/artifacts/{ident}/zip', stdout=out)
        need(android.file_sha(root / str(ident)) == digest, 'artifact digest differs')
    with ZipFile(root / '18460853519') as z:
        plan = json.loads(z.read('plan.json'))
    with ZipFile(root / '18460672934') as z:
        need(json.loads(z.read('owned-draft.json')) == dict(id=DRAFT, plan_sha256=PLAN),
             'draft ownership differs')

    need(hashlib.sha256(android.canonical(plan)).hexdigest() == PLAN, 'plan differs')
    rows = state(api, plan)
    allowed = set(plan['candidate'])
    for ident in PINS:
        with ZipFile(root / str(ident)) as z:
            for item in z.infolist():
                name = Path(item.filename).name
                if name not in allowed:
                    continue
                need(item.file_size == plan['candidate'][name]['size'], 'size mismatch')
                android.write_new(root / name, z.read(item))
                need('sha256:' + android.file_sha(root / name) == plan['candidate'][name]['digest'],
                     'unexpected input digest')
    for name in sorted(allowed - rows.keys()):
        need(state(api, plan) == rows, 'draft changed before upload')
        result = roles.asset_row(api.upload_asset(DRAFT, root / name, allowed), TEMP_TAG, allowed)
        need(result.name == name, 'unexpected receipt')
        rows[name] = result
        need(state(api, plan) == rows, 'draft changed after upload')
    verified = root / 'verified'
    verified.mkdir()
    for name, asset in rows.items():
        api.download_draft_asset(vars(asset), verified / name)
    roles.check_file_inventory(verified, plan['version'], 'combined')
    need(state(api, plan) == rows and len(rows) == 21, 'incomplete draft')


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as temp:
        recover(Path(temp))
