#!/usr/bin/env python3
"""Downloads the newest published release's `grayling` program for a target into a folder and prints its path (stdlib only).

    python3 fetch_release.py TARGET FOLDER      e.g. aarch64-apple-darwin, x86_64-pc-windows-msvc (a .zip), x86_64-unknown-linux-gnu (a .tar.gz)

GITHUB_TOKEN (optional) is only for the rate limit of the API; GITHUB_REPOSITORY defaults to algoprog/grayling.
"""
import io, json, os, sys, tarfile, urllib.request, zipfile

target, folder = sys.argv[1], sys.argv[2]
repo = os.environ.get("GITHUB_REPOSITORY") or "algoprog/grayling"
headers = {"Accept": "application/vnd.github+json"}
if os.environ.get("GITHUB_TOKEN"):
    headers["Authorization"] = "Bearer " + os.environ["GITHUB_TOKEN"]
get = lambda u, h=headers: urllib.request.urlopen(urllib.request.Request(u, headers=h), timeout=120).read()
rel = json.loads(get("https://api.github.com/repos/%s/releases/latest" % repo))  # the newest published (not draft, not pre-release) release
want = "grayling-%s-%s." % (rel["tag_name"].lstrip("v"), target)
asset = next(a for a in rel["assets"] if a["name"].startswith(want) and a["name"].endswith((".tar.gz", ".zip")))
data = get(asset["browser_download_url"], {"Accept": "application/octet-stream"})
os.makedirs(folder, exist_ok=True)
exe = "grayling.exe" if target.endswith("windows-msvc") else "grayling"
if asset["name"].endswith(".zip"):
    zipfile.ZipFile(io.BytesIO(data)).extractall(folder)
else:
    tarfile.open(fileobj=io.BytesIO(data)).extractall(folder, filter="data")
path = os.path.join(folder, exe)
if not os.path.exists(path):  # in a folder of the archive
    path = next(os.path.join(d, exe) for d, _, f in os.walk(folder) if exe in f)
os.chmod(path, 0o755)
print("release %s, asset %s" % (rel["tag_name"], asset["name"]), file=sys.stderr)
print(path)
