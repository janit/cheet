#!/usr/bin/env bash
set -euo pipefail

if [ $# -lt 2 ]; then
  echo "usage: demo/deploy.sh DOMAIN USER@HOST [ssh options...]"
  echo "Publishes the demo as static files behind Caddy at https://DOMAIN/."
  exit 2
fi
domain="$1"
host="$2"
shift 2
here="$(cd "$(dirname "$0")/.." && pwd)"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

(cd "$here" && cargo +stable build --quiet --release --target wasm32-unknown-unknown)
mkdir -p "$stage/site/js"
cp "$here/demo/index.html" "$here/demo/demo.css" "$here/demo/demo.js" "$here/LICENSE" "$stage/site/"
cp "$here/js/cricket.js" "$here/js/cricket-worklet.js" "$stage/site/js/"
mkdir -p "$stage/site/vendor"
cp "$here/demo/vendor/qrcode.js" "$stage/site/vendor/"
cp "$here/target/wasm32-unknown-unknown/release/cricket.wasm" "$stage/site/js/"
sed -i 's#"../js/#"./js/#g' "$stage/site/demo.js"
cat > "$stage/site.Caddyfile" <<CADDY
$domain {
	encode zstd gzip
	root * /var/www/cricket-$domain
	file_server
	header Cache-Control "no-cache"
}
CADDY
tar -C "$stage" -czf "$stage/upload.tgz" site site.Caddyfile
scp "$@" "$stage/upload.tgz" "$host:/tmp/cricket-$domain.tgz"

ssh "$@" "$host" "DOMAIN=$domain bash -s" <<'REMOTE'
set -euo pipefail
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
tar -C "$work" -xzf "/tmp/cricket-$DOMAIN.tgz"
rm -f "/tmp/cricket-$DOMAIN.tgz"
target="/var/www/cricket-$DOMAIN"
install -d -m 0755 "$target" "$target/js"
install -m 0644 "$work"/site/*.html "$work"/site/*.css "$work"/site/*.js "$work"/site/LICENSE "$target/"
install -m 0644 "$work"/site/js/* "$target/js/"
install -d -m 0755 "$target/vendor"
install -m 0644 "$work"/site/vendor/* "$target/vendor/"
site="/etc/caddy/cricket-$DOMAIN.Caddyfile"
main="/etc/caddy/Caddyfile"
backup="/etc/caddy/Caddyfile.pre-cricket-$DOMAIN"
[ -f "$backup" ] || cp -p "$main" "$backup"
had_site=0
[ -f "$site" ] && cp -p "$site" "$work/previous.Caddyfile" && had_site=1
install -m 0644 "$work/site.Caddyfile" "$site"
if ! grep -q "import cricket-$DOMAIN.Caddyfile" "$main"; then
  last_import="$(grep -n '^  import [a-z0-9.-]*\.Caddyfile$' "$main" | tail -1 | cut -d: -f1)"
  if [ -z "$last_import" ]; then
    echo "no per-site import lines found in $main; not touching it"
    exit 1
  fi
  sed -i "${last_import}a\\  import cricket-$DOMAIN.Caddyfile" "$main"
fi
if ! caddy validate --config "$main" --adapter caddyfile >/dev/null 2>"$work/caddy.err"; then
  cat "$work/caddy.err"
  cp -p "$backup" "$main"
  if [ "$had_site" = 1 ]; then cp -p "$work/previous.Caddyfile" "$site"; else rm -f "$site"; fi
  echo "caddy config invalid: put the old config back"
  exit 1
fi
systemctl reload caddy
echo "published https://$DOMAIN/ from $target"
REMOTE
