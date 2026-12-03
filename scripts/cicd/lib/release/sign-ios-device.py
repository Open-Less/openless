#!/usr/bin/env python3
"""Sign the validated iPhone app and keyboard for direct Beta distribution."""
import base64
from datetime import datetime, timezone
import hashlib
import os
from pathlib import Path
import plistlib
import re
import secrets
import subprocess
import sys
import tempfile


def command(*args):
    result = subprocess.run(args, capture_output=True)
    if result.returncode:
        # Some security(1) arguments contain keychain credentials.
        raise RuntimeError(f'{Path(args[0]).name} failed: {result.stderr.decode(errors="replace").strip()}')
    return result.stdout


def sign_device(app, destination, validator):
    def decode_secret(name):
        return base64.b64decode(''.join(os.environ.pop(name).split()), validate=True)

    certificate = decode_secret('IOS_DISTRIBUTION_P12_BASE64')
    cert_passphrase = os.environ.pop('IOS_DISTRIBUTION_P12_PASSWORD')
    profiles = [decode_secret(key) for key in ('IOS_APP_PROFILE_BASE64', 'IOS_KEYBOARD_PROFILE_BASE64')]
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination.parent) as temporary:
        work = Path(temporary)
        product = work / 'Payload' / app.name
        product.parent.mkdir()
        command('ditto', app, product)
        keyboard, = (product / 'PlugIns').glob('*.appex')
        keychain = work / 'signing.keychain-db'
        p12 = work / 'certificate.p12'
        p12.write_bytes(certificate)
        keychain_passphrase = secrets.token_hex(32)
        command('security', 'create-keychain', '-p', keychain_passphrase, keychain)
        try:
            command('security', 'unlock-keychain', '-p', keychain_passphrase, keychain)
            command('security', 'import', p12, '-k', keychain, '-P', cert_passphrase, '-T', '/usr/bin/codesign')
            command('security', 'set-key-partition-list', '-S', 'apple-tool:,apple:,codesign:', '-s', '-k', keychain_passphrase, keychain)
            identities = set(re.findall(r'\b([A-F0-9]{40})\b', command('security', 'find-identity', '-v', '-p', 'codesigning', keychain).decode()))
            entitlements = {}
            teams = set()
            device_sets = []
            for bundle, data in zip((product, keyboard), profiles):
                embedded = bundle / 'embedded.mobileprovision'
                embedded.write_bytes(data)
                profile = plistlib.loads(command('security', 'cms', '-D', '-i', embedded))
                info = plistlib.loads((bundle / 'Info.plist').read_bytes())
                grant = profile['Entitlements']
                team, = profile['TeamIdentifier']
                teams.add(team)
                app_id = grant['application-identifier']
                prefix, _, identifier = app_id.partition('.')
                group = info['OLAppGroupIdentifier']
                if (profile['ExpirationDate'].replace(tzinfo=timezone.utc) <= datetime.now(timezone.utc)
                        or grant.get('get-task-allow', False) or identifier != info['CFBundleIdentifier']
                        or prefix not in profile['ApplicationIdentifierPrefix']
                        or grant.get('com.apple.developer.team-identifier') != team
                        or group not in grant.get('com.apple.security.application-groups', [])):
                    raise ValueError(f'Invalid distribution profile for {bundle.name}')
                if not profile.get('ProvisionsAllDevices'):
                    device_sets.append(set(profile.get('ProvisionedDevices', [])))
                identities &= {hashlib.sha1(cert).hexdigest().upper() for cert in profile['DeveloperCertificates']}
                entitlements[bundle] = work / f'{bundle.name}.plist'
                entitlements[bundle].write_bytes(plistlib.dumps({
                    'application-identifier': app_id, 'com.apple.developer.team-identifier': team,
                    'com.apple.security.application-groups': [group], 'get-task-allow': False,
                }))
            if len(teams) != 1 or (device_sets and not set.intersection(*device_sets)):
                raise ValueError('App and keyboard profiles must permit installation on the same device')
            identity, = identities
            for item in sorted(product.rglob('*'), key=lambda p: len(p.parts), reverse=True):
                if item.suffix in ('.dylib', '.framework'):
                    command('codesign', '--force', '--sign', identity, '--keychain', keychain, item)
            for bundle in (keyboard, product):
                command('codesign', '--force', '--sign', identity, '--keychain', keychain,
                        '--generate-entitlement-der', '--entitlements', entitlements[bundle], bundle)
            archive = work / 'signed.ipa'
            command('ditto', '-c', '-k', '--norsrc', '--keepParent', product.parent, archive)
            unpacked = work / 'verify'
            command('ditto', '-x', '-k', archive, unpacked)
            final_app = unpacked / 'Payload' / app.name
            command('codesign', '--verify', '--deep', '--strict', final_app)
            subprocess.run([sys.executable, validator, final_app], check=True)
            os.replace(archive, destination)
        finally:
            command('security', 'delete-keychain', keychain)


if __name__ == '__main__':
    sign_device(*(Path(arg).resolve() for arg in sys.argv[1:]))
