#!/usr/bin/env python3
"""Report compressed APK members; do not modify or re-sign the APK."""
import collections
import os
import pathlib
import sys
import zipfile

BASELINE_BYTES = 23_363_655  # Verified stable v2.0.3, arm64 and embedded offline assets.
REQUIRED = {
    'lib/arm64-v8a/libclash.so', 'lib/arm64-v8a/libbridge.so',
    'assets/geoip.metadb', 'assets/geosite.dat',
}


def mib(n):
    return f'{n / 1_048_576:.2f}'


def inspect(apk):
    with zipfile.ZipFile(apk) as z:
        members = [x for x in z.infolist() if not x.is_dir()]
    names = collections.Counter(x.filename for x in members)
    native_abis = {x.filename.split('/')[1] for x in members if x.filename.startswith('lib/')}
    if native_abis != {'arm64-v8a'} or any(names[x] != 1 for x in REQUIRED):
        raise ValueError('APK requires exactly one embedded copy of each native/geo asset, ARM64 only')
    if any(x.file_size <= 0 for x in members if x.filename in REQUIRED):
        raise ValueError('Required APK member is empty')
    groups = collections.Counter()
    for x in members:
        name = x.filename
        group = ('Native libraries' if name.startswith('lib/') else
                 'Offline rule databases' if name in REQUIRED and name.startswith('assets/') else
                 'DEX' if name.endswith('.dex') and '/' not in name else
                 'Compiled resources' if name == 'resources.arsc' or name.startswith('res/') else 'Other')
        groups[group] += x.compress_size
    total = apk.stat().st_size
    delta = (total / BASELINE_BYTES - 1) * 100
    report = ['## ARM64 APK footprint', f'APK: **{mib(total)} MiB** ({total:,} bytes); vs verified v2.0.3: **{delta:+.2f}%**.',
              '', '| Component | Compressed MiB |', '|---|---:|']
    report += [f'| {name} | {mib(size)} |' for name, size in groups.most_common()]
    report += ['', '| Largest entries | Compressed MiB | Uncompressed MiB |', '|---|---:|---:|']
    report += [f'| `{x.filename}` | {mib(x.compress_size)} | {mib(x.file_size)} |'
               for x in sorted(members, key=lambda a: a.compress_size, reverse=True)[:8]]
    report += ['', 'The APK is measured, not repacked. Size regressions are a warning; do not remove required offline data or protocols to satisfy a budget.']
    return '\n'.join(report) + '\n', delta


def main():
    if len(sys.argv) != 2:
        raise SystemExit('Expected exactly one ARM64 APK path')
    report, delta = inspect(pathlib.Path(sys.argv[1]))
    print(report)
    if delta > 10:
        print('::warning::ARM64 APK grew by more than 10% relative to v2.0.3; review the component report.')
    if summary := os.environ.get('GITHUB_STEP_SUMMARY'):
        with open(summary, 'a', encoding='utf-8') as stream:
            stream.write(report)


if __name__ == '__main__':
    main()
