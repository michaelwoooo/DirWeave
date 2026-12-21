"""Prepare and validate the exact upload set; never creates a GitHub release."""
import hashlib
import pathlib
import re
import subprocess
import sys
import zipfile

Path = pathlib.Path
root = Path(__file__).resolve().parents[1]
version, directory = sys.argv[1:]
if not re.fullmatch(r'(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)', version):
    raise SystemExit('Expected a stable major.minor.patch version')
out = Path(directory).resolve()
prefix = f'DirWeave-{version}'


def notes(lang):
    text = (root / f'CHANGELOG{lang}.md').read_text(encoding='utf-8-sig')
    section = text.split('\n## ', 2)[1]
    title, body = section.split('\n', 1)
    if not title.startswith(version + ' (') or not body.strip():
        raise SystemExit(f'Update CHANGELOG{lang}.md for {version}')
    return ('## ' + section if lang else body.strip()) + '\n'


def write(name, text):
    with (out / name).open('x', encoding='utf-8', newline='\n') as file:
        file.write(text)


for kind in ['Setup', 'Portable']:
    exe = out / f'{prefix}-x64-{kind}.exe'
    digest = hashlib.sha256(exe.read_bytes()).hexdigest()
    write(exe.name + '.sha256', f'{digest}  {exe.name}\n')
write(f'{prefix}-notes.md', notes(''))
for language in ['zh-CN', 'zh-TW']:
    write(f'{prefix}-changelog.{language}.md', notes('.' + language))

# Do not copy arbitrary untracked files, caches or the publisher's signing profile.
tracked = subprocess.check_output(['git', 'ls-files', '--cached', '-z'], cwd=root)
paths = set(tracked.decode('utf-8').rstrip('\0').split('\0'))
paths.update('crates/app/assets/brand/dirweave' + suffix for suffix in
             ['.ico', '.svg', '-small.svg', '-32.png', '-96.png'])
paths.update(['README.en.md', '.github/assets/dirweave-classic.png'])
paths.add('crates/app/locales/brand.yml')
paths.update('crates/app/src/' + name for name in [
    'platform/everything.rs', 'platform/style_editor.rs', 'platform/style_editor/layout.rs',
    'platform/style_editor/native.rs', 'platform/style_editor/labels.tsv', 'xy_style.rs',
    'xy_style/fonts.rs', 'xy_style/list.rs', 'xy_style/schema.rs', 'xy_style/templates.rs'])
paths.add('tools/xtask/examples/dirweave_sign.rs')
paths.update('installer/' + name for name in [
    'DirWeave.md', 'build-dirweave.ps1', 'release-files.py', 'dirweave.nsi',
    'dirweave-header.bmp', 'dirweave-wizard.bmp', 'dirweave.pub'])
for name in paths:
    path = root / name
    if (not path.is_file() or path.resolve() != path or not path.is_relative_to(root)
            or path.parts[len(root.parts)] in ('.git', 'target')
            or path.suffix.lower() in ('.key', '.dpapi', '.p12', '.pfx', '.pem')
            or path.name.startswith('.env')):
        raise SystemExit(f'Unexpected source entry: {name}')
zip_path = out / (prefix + '-Source.zip')
with zipfile.ZipFile(zip_path, 'x', compression=zipfile.ZIP_DEFLATED) as archive:
    for name in sorted(paths):
        archive.write(root / name, f'{prefix}/{name}')
with zipfile.ZipFile(zip_path) as archive:
    if archive.testzip() is not None or len(archive.namelist()) != len(paths):
        raise SystemExit('Source archive integrity check failed')
print(f'Archived {len(paths)} files and generated update metadata')
