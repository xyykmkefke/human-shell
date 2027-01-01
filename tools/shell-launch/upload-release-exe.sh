#!/usr/bin/env bash
# 把本机构建的 Windows shell-launch.exe 补传到 human-shell 的 GitHub Release（替换同名资产）。
# Windows exe 依赖本机 fork + 预编译 mozjs（MOZJS_ARCHIVE），不在 release.yml 的 CI 里构建。
#
# 用法：
#   tools/shell-launch/upload-release-exe.sh <tag> <path/to/shell-launch.exe> [repo]
# 例：
#   tools/shell-launch/upload-release-exe.sh v1.3.6 D:/capy-build/servo-target/debug/shell-launch.exe
#
# 环境变量：
#   GH_TOKEN    GitHub token（缺省执行 `gh auth token`）
#   API_IP      api.github.com 直连 IP（受限网络下用 --resolve，可省略）
#   UPLOAD_IP   uploads.github.com 直连 IP（同上）
set -euo pipefail

tag="${1:?usage: upload-release-exe.sh <tag> <exe> [repo]}"
exe="${2:?usage: upload-release-exe.sh <tag> <exe> [repo]}"
repo="${3:-xyykmkefke/human-shell}"
[ -f "$exe" ] || {
  echo "exe not found: $exe" >&2
  exit 1
}
token="${GH_TOKEN:-$(gh auth token)}"
resolve_api=()
[ -n "${API_IP:-}" ] && resolve_api=(--resolve "api.github.com:443:${API_IP}")
resolve_upload=()
[ -n "${UPLOAD_IP:-}" ] && resolve_upload=(--resolve "uploads.github.com:443:${UPLOAD_IP}")

if command -v python3 >/dev/null 2>&1 && python3 -c "import sys" >/dev/null 2>&1; then
  PY=python3
else
  PY=python
fi
py() { "$PY" "$@"; }

release_json="$(curl -sS "${resolve_api[@]}" \
  -H "Authorization: Bearer $token" -H "Accept: application/vnd.github+json" \
  "https://api.github.com/repos/$repo/releases/tags/$tag")"
release_id="$(printf '%s' "$release_json" | py -c 'import json,sys; print(json.load(sys.stdin).get("id",""))')"
if [ -z "$release_id" ]; then
  echo "release not found for tag $tag in $repo" >&2
  exit 1
fi
echo "release $tag id=$release_id repo=$repo"

existing_ids="$(printf '%s' "$release_json" | py -c '
import json, sys
d = json.load(sys.stdin)
print(" ".join(str(a["id"]) for a in d.get("assets", []) if a["name"] == "shell-launch.exe"))')"
for id in $existing_ids; do
  curl -sS "${resolve_api[@]}" -X DELETE \
    -H "Authorization: Bearer $token" -H "Accept: application/vnd.github+json" \
    "https://api.github.com/repos/$repo/releases/assets/$id" >/dev/null
  echo "deleted existing asset $id"
done

sha="$(sha256sum "$exe" | cut -d' ' -f1)"
resp_file="$(mktemp)"
trap 'rm -f "$resp_file"' EXIT
asset_id=""
for attempt in 1 2 3 4; do
  http="$(curl -sS --max-time 1800 "${resolve_upload[@]}" -X POST \
    -H "Authorization: Bearer $token" -H "Accept: application/vnd.github+json" \
    -H "Content-Type: application/octet-stream" --data-binary @"$exe" \
    "https://uploads.github.com/repos/$repo/releases/$release_id/assets?name=shell-launch.exe" \
    -o "$resp_file" -w '%{http_code}' || true)"
  echo "upload attempt $attempt http=$http"
  if [ "$http" = "201" ] || [ "$http" = "422" ]; then
    asset_id="$(py -c '
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
errs = d.get("errors") or []
exists = d.get("message") == "Validation Failed" and any(e.get("code") == "already_exists" for e in errs)
print(("EXISTS:" + str(d.get("id", ""))) if exists else (str(d["id"]) if d.get("id") else ""))' "$resp_file")"
    case "$asset_id" in
    EXISTS:*)
      old_id="${asset_id#EXISTS:}"
      echo "asset already exists ($old_id), deleting and retrying"
      curl -sS "${resolve_api[@]}" -X DELETE \
        -H "Authorization: Bearer $token" -H "Accept: application/vnd.github+json" \
        "https://api.github.com/repos/$repo/releases/assets/$old_id" >/dev/null
      asset_id=""
      sleep 3
      continue
      ;;
    "") : ;;
    *) break ;;
    esac
  fi
  sleep 5
done
if [ -z "$asset_id" ]; then
  echo "upload failed, last response:" >&2
  cat "$resp_file" >&2
  echo >&2
  exit 1
fi
py -c '
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
print("asset id", d.get("id"), "name", d.get("name"), "size", d.get("size"), "state", d.get("state"), "digest", d.get("digest"), "msg", d.get("message"))' "$resp_file"
echo "local sha256=$sha"
