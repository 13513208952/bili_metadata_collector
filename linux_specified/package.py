"""Package the already-built Linux and Windows binaries and their license notices."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile
from zipfile import ZIP_DEFLATED, ZipFile

ROOT = Path(__file__).resolve().parents[1]
RELEASE = ROOT / 'release'
TEMP = ROOT / 'tmp'
TARGETS = {'linux': 'x86_64-unknown-linux-gnu', 'windows': 'x86_64-pc-windows-gnu'}
BINARIES = {'linux': ('collector', 'collector-gui'), 'windows': ('collector.exe',)}


def notices(path, target, env):
    metadata = json.loads(subprocess.check_output([
        'cargo', 'metadata', '--locked', '--format-version=1', '--features=gui',
        '--filter-platform', target,
    ], cwd=ROOT, env=env))
    active = {n['id'] for n in metadata['resolve']['nodes']}
    index = []
    with ZipFile(path, 'w', ZIP_DEFLATED, compresslevel=9, strict_timestamps=False) as archive:
        for pkg in sorted(metadata['packages'], key=lambda p: (p['name'], p['version'])):
            if pkg['id'] not in active or not pkg['source']:
                continue
            manifest = Path(pkg['manifest_path']).parent
            prefix = f"{pkg['name']}-{pkg['version']}"
            names = ('license', 'licenses', 'copying', 'notice', 'copyright', 'unlicense')
            files = {f for f in manifest.iterdir() if f.name.lower().split('.')[0].split('-')[0] in names}
            if pkg['license_file']:
                files.add(manifest / pkg['license_file'])
            if not files and pkg['readme']:
                files.add(manifest / pkg['readme'])
            for item in sorted(files):
                for file in sorted(item.rglob('*') if item.is_dir() else [item]):
                    if file.is_file() and file.resolve().is_relative_to(manifest):
                        archive.write(file, f'{prefix}/{file.relative_to(manifest)}')
            index.append(f"{prefix}\t{pkg['license'] or 'see bundled license file'}\t{pkg['repository'] or pkg['source']}")
        archive.writestr('INDEX.tsv', 'Package\tLicense options\tSource\n' + '\n'.join(index) + '\n')


def main():
    import tomllib
    with (ROOT / 'Cargo.toml').open('rb') as f:
        version = tomllib.load(f)['package']['version']
    env = dict(os.environ, CARGO_HOME=str(TEMP / 'cargo-home'), CARGO_TARGET_DIR=str(TEMP / 'build'),
               TMPDIR=str(TEMP / 'scratch'), TMP=str(TEMP / 'scratch'), TEMP=str(TEMP / 'scratch'))
    outputs = []
    with tempfile.TemporaryDirectory(dir=TEMP, prefix='package-') as directory:
        working = Path(directory)
        for system, target in TARGETS.items():
            name = f'bili_metadata_collector-v{version}-{system}-x86_64'
            third_party = working / f'{system}-notices.zip'
            notices(third_party, target, env)
            files = [(RELEASE / system / binary, binary) for binary in BINARIES[system]]
            files.extend([(ROOT / 'LICENSE', 'LICENSE'), (ROOT / 'README.md', 'README.md'),
                          (ROOT / '架构' / '表1.csv', '表1.csv'), (third_party, 'THIRD-PARTY-LICENSES.zip')])
            if system == 'linux':
                asset = RELEASE / f'{name}.tar.gz'
                with tarfile.open(asset, 'w:gz') as archive:
                    for source, filename in files:
                        archive.add(source, f'{name}/{filename}')
            else:
                asset = RELEASE / f'{name}.zip'
                with ZipFile(asset, 'w', ZIP_DEFLATED, compresslevel=9, strict_timestamps=False) as archive:
                    for source, filename in files:
                        archive.write(source, f'{name}/{filename}')
                    archive.writestr(f'{name}/WINDOWS-TEST-STATUS.txt', 'This x64 executable was cross-compiled and has not been tested on a physical Windows machine.\n')
            outputs.append(asset)
    with (RELEASE / 'SHA256SUMS').open('w', encoding='ascii') as file:
        for asset in outputs:
            with asset.open('rb') as payload:
                checksum = hashlib.file_digest(payload, 'sha256').hexdigest()
            print(f'{checksum}  {asset.name}', file=file)
            print(f'{asset.name}: {asset.stat().st_size:,} bytes')


if __name__ == '__main__':
    main()
