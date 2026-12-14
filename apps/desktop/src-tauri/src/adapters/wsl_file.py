"""Fixed WSL resource protocol. All input is data on stdin."""
import base64
import itertools
import json
import os
from pathlib import PurePosixPath as Posix
import pwd
import re
import secrets
import shutil
import signal
import stat
import sys
import xml.etree.ElementTree as ET
import zipfile

MAX = 4 * 1024 * 1024
UID = os.geteuid()
HOME = Posix(pwd.getpwuid(UID).pw_dir)
DIRECTORY = os.O_RDONLY | os.O_CLOEXEC | os.O_DIRECTORY | os.O_NOFOLLOW
REGULAR = os.O_RDONLY | os.O_CLOEXEC | os.O_NOFOLLOW | os.O_NONBLOCK


def local(value):
    path = Posix(value)
    if not path.is_absolute() or path.anchor != "/" or ".." in path.parts:
        raise ValueError()
    return path


def routes():
    cli_home = os.environ.get("COPILOT_HOME") or str(HOME / ".copilot")
    cli = os.environ.get("COPILOT_PROVIDERS_CONFIG") or str(local(cli_home) / "providers.json")
    config = os.environ.get("XDG_CONFIG_HOME") or str(HOME / ".config")
    return {"cli": cli, "jetBrains": str(local(config) / "github-copilot/byok.json")}


def open_directory(path, create=False):
    fd = os.open("/", DIRECTORY)
    try:
        for part in path.parts[1:]:
            try:
                child = os.open(part, DIRECTORY, dir_fd=fd)
            except FileNotFoundError:
                if not create or os.fstat(fd).st_uid != UID:
                    raise
                try:
                    os.mkdir(part, mode=0o700, dir_fd=fd)
                except FileExistsError:
                    pass
                child = os.open(part, DIRECTORY, dir_fd=fd)
            os.close(fd)
            fd = child
            info = os.fstat(fd)
            if info.st_uid not in (0, UID) or info.st_mode & 0o022:
                raise PermissionError()
        return fd
    except BaseException:
        os.close(fd)
        raise


def read_at(fd, name, limit, private=False):
    file = os.open(name, REGULAR, dir_fd=fd)
    with os.fdopen(file, "rb") as stream:
        before = os.fstat(file)
        mode = stat.S_IMODE(before.st_mode)
        if not stat.S_ISREG(before.st_mode) or before.st_size > limit:
            raise PermissionError()
        if private and (before.st_uid != UID or before.st_nlink != 1 or mode != 0o600):
            raise PermissionError()
        data = stream.read(limit + 1)
        now = os.stat(name, dir_fd=fd, follow_symlinks=False)
        if len(data) > limit or (before.st_dev, before.st_ino, before.st_mtime_ns, before.st_size) != (
                now.st_dev, now.st_ino, now.st_mtime_ns, now.st_size):
            raise ValueError()
    return data


def read_public(path, limit):
    fd = open_directory(path.parent)
    try:
        return read_at(fd, path.name, limit)
    finally:
        os.close(fd)


def cli_version():
    exe = shutil.which("copilot")
    if not exe:
        return None
    path = Posix(os.path.realpath(exe))
    candidates = [path.parent / "package.json"]
    if len(path.parents) > 1:
        candidates.append(path.parents[1] / "lib/node_modules/@github/copilot/package.json")
    for candidate in candidates:
        try:
            package = json.loads(read_public(candidate, 128 * 1024))
            version = package.get("version")
            if package.get("name") in ("@github/copilot", "@github/copilot-linux-x64",
                                       "@github/copilot-linux-arm64") and isinstance(version, str):
                return version[:64]
        except (OSError, ValueError, TypeError):
            pass
    return ""


def jetbrains_plugins():
    config = local(os.environ.get("XDG_CONFIG_HOME") or str(HOME / ".config"))
    root = local(os.environ.get("XDG_DATA_HOME") or str(HOME / ".local/share")) / "JetBrains"
    found = []
    try:
        profiles = open_directory(root)
    except OSError:
        return found
    try:
        with os.scandir(profiles) as entries:
            profile_names = sorted(entry.name for entry in itertools.islice(entries, 128))
        for profile in profile_names[:32]:
            if not re.fullmatch(r"[A-Za-z][A-Za-z0-9]+20[0-9]{2}\.[0-9]+(?:\.[0-9]+)?", profile):
                continue
            try:
                disabled = read_public(config / "JetBrains" / profile / "disabled_plugins.txt", 65536)
            except FileNotFoundError:
                disabled = b""
            except (OSError, ValueError):
                continue
            if b"com.github.copilot" in disabled.splitlines():
                continue
            plugins = root / profile
            try:
                plugin_fd = open_directory(plugins)
            except OSError:
                continue
            try:
                with os.scandir(plugin_fd) as entries:
                    names = [entry.name for entry in itertools.islice(entries, 128)
                             if "copilot" in entry.name.lower()][:8]
            finally:
                os.close(plugin_fd)
            for name in names:
                version = plugin_version(plugins / name / "lib")
                if version:
                    found.append({"profile": profile, "version": version})
                    break
    finally:
        os.close(profiles)
    return found[:16]


def plugin_version(folder):
    try:
        fd = open_directory(folder)
    except OSError:
        return None
    try:
        with os.scandir(fd) as entries:
            names = [entry.name for entry in itertools.islice(entries, 128) if entry.name.endswith(".jar")
                     and ("copilot" in entry.name.lower() or entry.name.startswith("core-"))][:24]
        for name in names:
            try:
                jar = os.open(name, REGULAR, dir_fd=fd)
                with os.fdopen(jar, "rb") as stream:
                    info = os.fstat(jar)
                    if not stat.S_ISREG(info.st_mode) or info.st_size > 64 * 1024 * 1024:
                        continue
                    with zipfile.ZipFile(stream) as archive:
                        descriptor = archive.getinfo("META-INF/plugin.xml")
                        if descriptor.file_size > 128 * 1024:
                            continue
                        raw = archive.read(descriptor)
                if b"<!DOCTYPE" in raw.upper() or b"<!ENTITY" in raw.upper():
                    continue
                xml = ET.fromstring(raw)
                if xml.tag == "idea-plugin" and xml.findtext("id", "").strip() == "com.github.copilot" \
                        and xml.findtext("vendor", "").strip() in ("GitHub", "GitHub, Inc."):
                    return xml.findtext("version", "").strip()[:64]
            except (OSError, ValueError, KeyError, ET.ParseError, zipfile.BadZipFile):
                continue
    finally:
        os.close(fd)
    return None


def read_optional(fd, name):
    try:
        return read_at(fd, name, MAX, private=True)
    except FileNotFoundError:
        return None


def file_request(request):
    kind = request["surface"]
    if UID == 0 or UID != request["uid"] or kind not in ("cli", "jetBrains", "mountedCli"):
        raise PermissionError()
    path = local(request["path"])
    if not path.is_relative_to(HOME) or path == HOME:
        raise PermissionError()
    if kind == "mountedCli":
        if path.name != "providers.json":
            raise PermissionError()
    elif path != local(routes()[kind]):
        raise ValueError()
    if kind == "cli" and (path.suffix != ".json" or path.name.lower() in (
            "config.json", "settings.json", "auth.json", "credentials.json", "tokens.json", "state.json")):
        raise PermissionError()
    try:
        fd = open_directory(path.parent, create=request["op"] == "write" and request["after"] is not None)
    except FileNotFoundError:
        if request["op"] == "read":
            return {"bytes": None}
        raise
    try:
        if os.fstat(fd).st_uid != UID:
            raise PermissionError()
        before = read_optional(fd, path.name)
        if request["op"] == "read":
            return {"bytes": None if before is None else base64.b64encode(before).decode("ascii")}
        if request["op"] != "write":
            raise ValueError()
        expected = decode(request["before"])
        after = decode(request["after"])
        if expected != before:
            return {"changed": True}
        if after is None:
            if read_optional(fd, path.name) != expected:
                return {"changed": True}
            if before is not None:
                os.unlink(path.name, dir_fd=fd)
                os.fsync(fd)
            return {"ok": True}
        temp = ".copilot-byok-" + secrets.token_hex(16)
        try:
            out = os.open(temp, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600, dir_fd=fd)
            with os.fdopen(out, "wb") as stream:
                os.fchmod(stream.fileno(), 0o600)
                if stat.S_IMODE(os.fstat(stream.fileno()).st_mode) != 0o600:
                    raise PermissionError()
                stream.write(after)
                stream.flush()
                os.fsync(stream.fileno())
            fresh = open_directory(path.parent)
            try:
                if not os.path.samestat(os.fstat(fresh), os.fstat(fd)) or read_optional(fd, path.name) != expected:
                    return {"changed": True}
            finally:
                os.close(fresh)
            os.replace(temp, path.name, src_dir_fd=fd, dst_dir_fd=fd)
            os.fsync(fd)
            return {"ok": True}
        finally:
            try:
                os.unlink(temp, dir_fd=fd)
            except FileNotFoundError:
                pass
    finally:
        os.close(fd)


def decode(encoded):
    if encoded is None:
        return None
    data = base64.b64decode(encoded, validate=True)
    if len(data) > MAX:
        raise ValueError()
    return data


try:
    signal.alarm(8)
    maximum = 12 * 1024 * 1024
    raw = sys.stdin.buffer.read(maximum + 1)
    if len(raw) > maximum:
        raise ValueError()
    request = json.loads(raw)
    if request == {"op": "probe"}:
        result = {"uid": UID, "home": str(HOME), "routes": routes(), "cliVersion": cli_version(),
                  "jetBrains": jetbrains_plugins(), "server": [
                      name for name in (".vscode-server", ".vscode-server-insiders")
                      if (HOME / name).is_dir() and not (HOME / name).is_symlink()]}
    else:
        result = file_request(request)
    print(json.dumps(result, ensure_ascii=True), flush=True)
except (OSError, ValueError, TypeError, KeyError):
    print('{"unavailable":true}', flush=True)
