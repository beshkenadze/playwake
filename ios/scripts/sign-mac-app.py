"""Sign a built Mac Catalyst app with Developer ID: nested code first, the app last.

    python3 sign-mac-app.py <Playwake.app> <identity-sha1>

Every bundle (Sparkle's XPC services, Updater.app, frameworks, the updater
plug-in) and every loose Mach-O file (Sparkle's Autoupdate) is signed with the
hardened runtime and a secure timestamp. Never launches the app.
"""
from pathlib import Path
import plistlib
import re
import subprocess
import sys

app = Path(sys.argv[1]).resolve()
identity = sys.argv[2]
if not re.fullmatch(r'[A-Fa-f0-9]{40}', identity):
    sys.exit('identity must be the SHA-1 of a Developer ID Application certificate')

BUNDLES = {'.app', '.framework', '.xpc', '.appex', '.bundle'}
MACHO = {bytes.fromhex(m) for m in ['feedface', 'feedfacf', 'cefaedfe', 'cffaedfe',
                                     'cafebabe', 'bebafeca', 'cafebabf', 'bfbafeca']}

paths = [p for p in app.rglob('*') if not p.is_symlink()]
bundles = [p for p in paths if p.is_dir() and p.suffix in BUNDLES]

# Main executables are signed together with their bundle, not on their own.
principals = set()
for bundle in [app, *bundles]:
    if bundle.suffix == '.framework':
        principals.add((bundle / bundle.stem).resolve())
        continue
    info = bundle / 'Contents/Info.plist'
    if info.is_file():
        with info.open('rb') as stream:
            executable = plistlib.load(stream).get('CFBundleExecutable')
        if executable:
            principals.add((bundle / 'Contents/MacOS' / executable).resolve())

loose = []
for path in paths:
    if path.is_file() and path.resolve() not in principals:
        with path.open('rb') as stream:
            if stream.read(4) in MACHO:
                loose.append(path)

for path in [*sorted([*bundles, *loose], key=lambda p: (-len(p.parts), str(p))), app]:
    command = ['codesign', '--force', '--options', 'runtime', '--timestamp', '--sign', identity]
    if 'XPCServices' in path.parts:
        command.append('--preserve-metadata=entitlements')
    print('Signing ' + (str(path.relative_to(app)) if path != app else app.name), flush=True)
    subprocess.run([*command, str(path)], check=True)
    details = subprocess.check_output(['codesign', '-dvv', str(path)], stderr=subprocess.STDOUT, text=True)
    if 'Authority=Developer ID Application:' not in details or 'Timestamp=' not in details:
        sys.exit('missing Developer ID or timestamp: ' + str(path))
    if 'runtime' not in details:
        sys.exit('missing hardened runtime: ' + str(path))
subprocess.run(['codesign', '--verify', '--deep', '--strict', str(app)], check=True)
