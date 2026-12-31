"""Run Configarr as plugin.toml names it, against a real Sonarr and Radarr, and say what each run came to."""
import json, os, pathlib, secrets, subprocess, sys, tempfile, time, tomllib, urllib.request

SONARR = "lscr.io/linuxserver/sonarr@sha256:44b06045a98bc1f237b9ffefc4b28dab64cb29305e4a2a94875ae93b5224e4cc"
RADARR = "lscr.io/linuxserver/radarr@sha256:70ac2568d013c5dbdd19c4d44096aa21bf6bd4f72df1c0acbb5a032074b3ca3d"
service = next(s for s in tomllib.load(open("plugin.toml", "rb"))["service"] if s["id"] == "configarr")
IMAGE, ARGS = f'{service["image"]}@{service["digest"]}', service["args"]
USER = f"{os.getuid()}:{os.getgid()}"
ROOT = pathlib.Path(tempfile.mkdtemp())
shared, own = ROOT / "configarr", ROOT / "adapter"
shared.mkdir(); own.mkdir(mode=0o700)
KEYS = {"sonarr": secrets.token_hex(16), "radarr": secrets.token_hex(16)}
WRONG = secrets.token_hex(16)
wrong = []

def check(what, held):
    print(("ok    " if held else "WRONG ") + what, flush=True)
    if not held:
        wrong.append(what)

def docker(*args, **more):
    return subprocess.run(["docker", *args], text=True, capture_output=True, **more)

CONFINED = ["--user", USER, "--read-only", "--cap-drop", "ALL", "--security-opt", "no-new-privileges"]

def configarr(args):
    env = [part for name, value in service["env"].items() for part in ("-e", f"{name}={value}")]
    done = subprocess.run(["docker", "run", "--rm", "--network", "probe", *CONFINED, "--tmpfs", "/tmp", *env,
        "-v", f"{shared}:/config", IMAGE, *args], text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    lines = [line for line in done.stdout.splitlines() if line.strip()]
    for name, key in [*KEYS.items(), ("wrong", WRONG)]:
        check(f"  the {name} key is in none of its lines", key not in done.stdout)
    return done.returncode, lines

SHIPPED = pathlib.Path("config/configarr/config.yml").read_text()
def written(radarr_at="http://radarr:7878", radarr_key=None, more=""):
    config = SHIPPED.replace("enabled: false", "enabled: true").replace("http://radarr:7878", radarr_at) + more
    (shared / "config.yml").write_text(config)
    (shared / "secrets.yml").write_text(f'sonarr_api_key: "{KEYS["sonarr"]}"\nradarr_api_key: "{radarr_key or KEYS["radarr"]}"\n')

def synced():
    report = shared / "diff-report.json"
    return sorted(one["arrType"] for one in json.loads(report.read_text())["instances"]) if report.exists() else None

def kept():
    time.sleep(12)
    file = own / "lemonfiber-synced.json"
    held = json.loads(file.read_text())["synced"] if file.exists() else {}
    return {kind: [one["at"] for one in names.values()] for kind, names in held.items()}

def tail(lines):
    print("\n".join("      | " + line for line in lines[-20:]), flush=True)

shell = docker("run", "--rm", IMAGE, "sh", "-c", "set -o pipefail; false | true")
check(f"the image's shell knows pipefail: exit {shell.returncode} {shell.stderr.strip()}", shell.returncode == 1 and not shell.stderr.strip())
for program in ("dumb-init", "tee", "grep"):
    check(f"the image has {program}", docker("run", "--rm", IMAGE, "sh", "-c", f"command -v {program}").returncode == 0)

docker("network", "create", "probe", check=True)
for name, image, port in (("sonarr", SONARR, 8989), ("radarr", RADARR, 7878)):
    docker("run", "-d", "--name", name, "--network", "probe", "-p", f"127.0.0.1:{port}:{port}",
        "-e", f"{name.upper()}__AUTH__APIKEY={KEYS[name]}", image, check=True)
    for _ in range(60):
        try:
            ask = urllib.request.Request(f"http://127.0.0.1:{port}/api/v3/system/status", headers={"X-Api-Key": KEYS[name]})
            print(name, json.load(urllib.request.urlopen(ask, timeout=5))["version"], flush=True)
            break
        except Exception:
            time.sleep(3)
    else:
        sys.exit(f"{name} did not come up")

def profiles(port, key):
    ask = urllib.request.Request(f"http://127.0.0.1:{port}/api/v3/qualityprofile", headers={"X-Api-Key": key})
    return sorted(one["name"] for one in json.load(urllib.request.urlopen(ask, timeout=10)))

written()
(own / "lemonfiber.key").write_text(secrets.token_hex(24)); (own / "lemonfiber.key").chmod(0o600)
docker("run", "-d", "--name", "adapter", *CONFINED, "-v", f"{own}:/config", "-v", f"{shared}:/configarr", "configarr-adapter:probe", check=True)

print("\n== one curator fails, the other is there")
before = profiles(8989, KEYS["sonarr"])
written(radarr_at="http://radarr-is-not-there:7878")
code, lines = configarr(ARGS); tail(lines)
check(f"it exits 1: {code}", code == 1)
check("its last line names the curator that failed", "Failure during configuring: RADARR - films" in lines[-1])
check(f"the good one was synced: {synced()}", synced() == ["SONARR"])
after = profiles(8989, KEYS["sonarr"])
check(f"Sonarr holds a profile it did not: {sorted(set(after) - set(before))}", len(after) > len(before))
first = kept(); check(f"the adapter kept Sonarr's time alone: {first}", set(first) == {"sonarr"})

print("\n== a curator refuses the key")
written(radarr_key=WRONG)
code, lines = configarr(ARGS); tail(lines)
check(f"it exits 1: {code}", code == 1)
check("its last line names the curator that failed", "Failure during configuring: RADARR - films" in lines[-1])

print("\n== both are there")
written()
code, lines = configarr(ARGS); tail(lines[-6:])
check(f"it exits 0: {code}", code == 0)
check(f"both were synced: {synced()}", synced() == ["RADARR", "SONARR"])
both = kept(); check(f"the adapter kept both times: {both}", set(both) == {"sonarr", "radarr"})

print("\n== then one fails again")
written(radarr_at="http://radarr:7879")
code, lines = configarr(ARGS); tail(lines[-6:])
check(f"it exits 1: {code}", code == 1)

print("\n== Configarr itself stops")
written(more="\nnot_a_key_it_knows: true\n")
alone, _ = configarr(["dumb-init", "node", "index.js"])
code, lines = configarr(ARGS); tail(lines)
check(f"it keeps Configarr's own exit code: {alone} and {code}", code == alone and code != 0)
later = kept(); check(f"no failed run took an earlier time away: {later}", all(later.get(kind, [0])[0] >= at[0] for kind, at in both.items()))
print(docker("logs", "adapter").stderr)
print("\nWRONG: " + "; ".join(wrong) if wrong else "\neverything held")
sys.exit(bool(wrong))
