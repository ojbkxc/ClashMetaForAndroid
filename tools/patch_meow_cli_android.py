#!/usr/bin/env python3
"""Patch exact pinned standalone CLI: service subcommands are desktop-only."""
import hashlib
from pathlib import Path
import subprocess
import sys

REV = '5ace53975cb654b8d26b7359bbe7390cb2c7ef61'
BASE = Path('crates/meow-app/src')
CFG = b'#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]'
PATCHES = {
    'main.rs': (
        'a8a599cbb463aad4143b300cf9f70a45f30a05b8e19a75b20ebc9fc014bea079',
        'dd8bc2cca6802f91c55c9b818bdf82d6ee8c8db5a927c1d30e6d9d2930b44e25',
        ((b'    /// Install as a system service\n    Install {', b'    /// Install as a system service\n    '+CFG+b'\n    Install {'),
         (b'    /// Uninstall the system service\n    Uninstall,', b'    /// Uninstall the system service\n    '+CFG+b'\n    Uninstall,'),
         (b'    /// Show service status\n    Status,', b'    /// Show service status\n    '+CFG+b'\n    Status,')),
    ),
    'subcommands.rs': (
        'c19169d01d186e8377afb721cd074ba3149e316d44c47c0f48c9def650f8ca15',
        '7ae43cf4a9a708bf78c27d12861151f292e49a7b63675c9e1009ab7e78c6ceae',
        tuple((b'        '+line, b'        '+CFG+b'\n        '+line) for line in (
            b'Command::Install { config } => {',
            b'Command::Uninstall => uninstall_service(),',
            b'Command::Status => service_status(),',
        )),
    ),
}

def sha(data):
    return hashlib.sha256(data).hexdigest()

def patch_bytes(name, data):
    before, after, edits = PATCHES[name]
    if sha(data) != before:
        raise ValueError(f'{name}: pinned source differs')
    for original, replacement in edits:
        if data.count(original) != 1:
            raise ValueError(f'{name}: exact replacement count differs')
        data = data.replace(original, replacement, 1)
    if sha(data) != after:
        raise ValueError(f'{name}: resulting source differs')
    return data

def apply(source):
    git = lambda *args: subprocess.check_output(['git', '-C', str(source), *args], text=True).strip()
    if git('rev-parse', 'HEAD') != REV or git('status', '--porcelain'):
        raise ValueError('wrong or dirty standalone meow source revision')
    pending = {}
    for name in PATCHES:
        path = source / BASE / name
        if not path.is_file() or path.is_symlink() or path.resolve() != path:
            raise ValueError(f'{name}: missing regular source')
        pending[path] = patch_bytes(name, path.read_bytes())
    for path, data in pending.items():
        path.write_bytes(data)
        if sha(path.read_bytes()) != PATCHES[path.name][1]:
            raise ValueError(f'{path.name}: write verification failed')
    if set(git('diff', '--name-only').splitlines()) != {str(BASE / name) for name in PATCHES}:
        raise ValueError('unexpected standalone source modifications')
    print('Pinned CLI service subcommands gated to Linux/macOS/Windows; Android remains standalone only.')

if __name__ == '__main__':
    if len(sys.argv) != 2:
        raise SystemExit('usage: patch_meow_cli_android.py <isolated checkout>')
    apply(Path(sys.argv[1]).resolve(strict=True))
