"""Provision locked public archives and Git objects separately from offline gates."""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import tomllib
import urllib.request
from discipline import vendor_packages

COMMAND = 'python3 -B ci/provision_vendor.py'


def git(repo, *args):
    environment = dict(os.environ, GIT_NO_REPLACE_OBJECTS='1', GIT_NO_LAZY_FETCH='1')
    completed = subprocess.run(['git', '-C', str(repo), *args], check=True, stdout=subprocess.PIPE, env=environment)
    return completed.stdout


def committed_lock(root, commit, path='Cargo.lock'):
    return git(root, 'show', f'{commit}:{path}')


def lock_packages(data):
    packages = tomllib.loads(data.decode())['package']
    identities = set()
    for package in packages:
        key = (package['name'], package['version'], package.get('source', 'path'))
        if key in identities:
            raise ValueError('duplicate locked package identity')
        identities.add(key)
    return packages


def locked_git_directory(base, location, revision):
    """Select one offline object store by the lock's full locator and revision."""
    if not location.startswith('https://') or not re.fullmatch(r'[0-9a-f]{40}', revision):
        raise ValueError('locked Git source has an unsupported locator')
    key = hashlib.sha256((location + '\n' + revision).encode()).hexdigest()[:24]
    return Path(base) / f'{key}.git'


def archive_directory(root):
    """A declared external input, never Cargo's incidental registry cache."""
    directory = Path(os.environ.get('PN_VENDOR_ARCHIVES', '~/.cache/peer-network/vendor-archives')).expanduser().resolve()
    if directory.is_relative_to(root.resolve()):
        raise ValueError('vendor archive directory must be outside the repository')
    return directory


def archive_name(name, version):
    if not re.fullmatch(r'[A-Za-z0-9_-]+', name) or not re.fullmatch(r'[A-Za-z0-9.+_-]+', version):
        raise ValueError('invalid vendor archive identity')
    return f'{name}-{version}.crate'


def checked_archive(root, name, version, checksum):
    """Read exactly one pinned archive offline; never search or fetch."""
    path = archive_directory(root) / archive_name(name, version)
    if not path.is_file() or path.is_symlink():
        raise ValueError(f'vendor archive unavailable: {path}; provision with {COMMAND}')
    if hashlib.sha256(path.read_bytes()).hexdigest() != checksum:
        raise ValueError(f'vendor archive checksum differs: {path}; provision with {COMMAND}')
    return path


def fetch_archive(root, name, version, checksum, opener=urllib.request.urlopen):
    """Verify before atomic installation; a failed fetch leaves no new archive."""
    filename = archive_name(name, version)
    url = f'https://static.crates.io/crates/{name}/{filename}'
    with opener(url) as response:
        data = response.read()
    if hashlib.sha256(data).hexdigest() != checksum:
        raise ValueError(f'vendor archive fetch checksum differs: {filename}')
    directory = archive_directory(root)
    directory.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=directory, delete=False) as output:
        temporary = Path(output.name)
        try:
            output.write(data)
            output.flush()
            os.fsync(output.fileno())
            os.replace(temporary, directory / filename)
        finally:
            temporary.unlink(missing_ok=True)
    return checked_archive(root, name, version, checksum)


def provision_git_objects(root, packages):
    """Prepare every locked Git source and Cargo's offline checkout material."""
    sources = {item['source'] for item in packages if item.get('source', '').startswith('git+')}
    declared = os.environ.get('PN_INSTALLATION_GIT_OBJECTS', '')
    base = Path(declared)
    if not declared or not base.is_absolute() or base.is_relative_to(root.resolve()) or base.is_symlink():
        raise ValueError('declare an absolute PN_INSTALLATION_GIT_OBJECTS directory outside the checkout before provisioning')
    base.mkdir(parents=True, exist_ok=True)
    for source in sorted(sources):
        location, revision = source[4:].split('?rev=', 1)
        revision, pinned = revision.split('#', 1)
        if pinned != revision:
            raise ValueError('locked Git source has an unsupported locator')
        destination = locked_git_directory(base, location, revision)
        if not destination.exists():
            with tempfile.TemporaryDirectory(prefix='installation-git-', dir=base) as directory:
                staged = Path(directory) / 'objects.git'
                fetched = subprocess.run(['git', 'clone', '--mirror', location, str(staged)],
                                         capture_output=True, text=True, check=False)
                if fetched.returncode != 0:
                    raise ValueError(f'locked Git source fetch failed: {location} status={fetched.returncode}')
                try:
                    git(staged, 'cat-file', '-e', f'{revision}^{{commit}}')
                except (OSError, subprocess.CalledProcessError) as error:
                    raise ValueError(f'fetched Git repository lacks locked object: {revision}') from error
                os.replace(staged, destination)
        if destination.is_symlink() or git(destination, 'config', '--get', 'remote.origin.url').decode().strip() != location:
            raise ValueError(f'locked Git source origin differs: {location}')
        try:
            git(destination, 'cat-file', '-e', f'{revision}^{{commit}}')
        except (OSError, subprocess.CalledProcessError) as error:
            raise ValueError(f'locked Git object missing: {revision}; reprovision PN_INSTALLATION_GIT_OBJECTS') from error
        print(f'GIT-PROVISION revision={revision} directory={destination} status=verified', flush=True)
    print(f'GIT-PROVISION sources={len(sources)} status=verified', flush=True)


GRAPHS = (
    ('Cargo.toml', 'Cargo.lock', True),
    ('packages/wallet/fuzz/Cargo.toml', 'packages/wallet/fuzz/Cargo.lock', False),
    ('packages/interchange/fuzz/Cargo.toml', 'packages/interchange/fuzz/Cargo.lock', False),
)


def selected_lock_packages(root, commit, *, offline=False):
    """Use Cargo's all-feature, all-target graph to select provisioned identities."""
    locked = {}
    selected = set()
    for manifest, lock_path, workspace in GRAPHS:
        for package in lock_packages(committed_lock(root, commit, lock_path)):
            key = package['name'], package['version']
            old = locked.setdefault(key, package)
            if (old.get('source'), old.get('checksum')) != (package.get('source'), package.get('checksum')):
                raise ValueError(f'locked identity differs across graphs: {key}')
        command = ['cargo', 'tree', '--manifest-path', manifest, '--all-features',
                   '--target', 'all', '--prefix', 'none', '--locked']
        if offline:
            command.append('--offline')
        if workspace:
            command.append('--workspace')
        result = subprocess.run(command, cwd=root, capture_output=True, text=True, check=False)
        if result.returncode:
            raise ValueError(f'Cargo graph selection failed for {manifest}: {result.stderr.strip()}')
        graph = set()
        for line in result.stdout.splitlines():
            match = re.match(r'^([^ ]+) v([^ ]+)(?: |$)', line)
            if match:
                graph.add(match.groups())
        if not graph or graph - locked.keys():
            raise ValueError(f'Cargo graph selection has unknown or empty identity: {manifest}')
        selected.update(graph)
        print(f'VENDOR-GRAPH manifest={manifest} selected={len(graph)} status=resolved', flush=True)
    omitted = sorted(locked.keys() - selected)
    print(f'VENDOR-SELECTION locked={len(locked)} selected={len(selected)} omitted={omitted}', flush=True)
    return [locked[key] for key in sorted(selected)]


def provision(root):
    """Provision the three selected graphs outside the offline entry."""
    packages = selected_lock_packages(root, git(root, 'rev-parse', 'HEAD').decode().strip())
    rows = {(item['name'], item['version'], item['checksum']) for item in packages
            if item.get('source', '').startswith('registry+')}
    for row in vendor_packages(root):
        if row['mode'] != 'patch':
            continue
        evidence = json.loads((root / row['content_manifest']).read_text())
        if (evidence['name'], evidence['version']) != (row['name'], row['version']):
            raise ValueError('vendor archive provisioning identity differs')
        checksum = evidence['archive_checksum']
        if not re.fullmatch(r'[0-9a-f]{64}', checksum):
            raise ValueError('invalid vendor archive checksum')
        rows.add((row['name'], row['version'], checksum))
    for name, version, checksum in sorted(rows):
        try:
            path = checked_archive(root, name, version, checksum)
        except ValueError:
            path = fetch_archive(root, name, version, checksum)
        print(f'VENDOR-ARCHIVE name={name} version={version} checksum={checksum} path={path} status=verified', flush=True)
    print(f'VENDOR-PROVISION archives={len(rows)} directory={archive_directory(root)} status=verified', flush=True)
    provision_git_objects(root, packages)
    for manifest, _lock, workspace in GRAPHS:
        command = ['cargo', 'tree', '--manifest-path', manifest, '--all-features',
                   '--target', 'all', '--prefix', 'none', '--offline', '--locked']
        if workspace:
            command.append('--workspace')
        checked = subprocess.run(command, cwd=root, stdout=subprocess.DEVNULL,
                                 stderr=subprocess.PIPE, text=True, check=False)
        if checked.returncode:
            raise ValueError(f'offline graph unavailable after provisioning: {manifest}: {checked.stderr.strip()}')
    print('VENDOR-PROVISION offline-graphs=ready', flush=True)


if __name__ == '__main__':
    provision(Path.cwd())
