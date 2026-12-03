#!/usr/bin/env bash
# Installs or upgrades YSFBMDirect on pi-star. An existing configuration is kept.

[ "$UID" -eq 0 ] || exec sudo "$0" "$@"

set -e

REPO="https://github.com/stefanolande/YSFBMDirect"
RAW="https://raw.githubusercontent.com/stefanolande/YSFBMDirect/master"
DIR=/opt/YSFBMDirect

echo "Installing YSFBMDirect"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

curl -fsSL "$REPO/releases/latest/download/ysfbmdirect-arm" -o "$tmp/ysfbmdirect"
curl -fsSL "$RAW/YSFBMDirect.conf.example" -o "$tmp/YSFBMDirect.conf.example"
curl -fsSL "$RAW/ysfbmdirect.service" -o "$tmp/ysfbmdirect.service"
chmod 755 "$tmp/ysfbmdirect"

if systemctl cat ysfbmdirect.service >/dev/null 2>&1; then
  systemctl stop ysfbmdirect.service || true
fi

# Escapes a value for the replacement part of a sed expression.
sed_escape() {
  printf '%s' "$1" | sed -e 's/[\/&|]/\\&/g'
}

if [[ -f $DIR/YSFBMDirect.conf ]]; then
  echo "Keeping the existing configuration $DIR/YSFBMDirect.conf"
  cp "$DIR/YSFBMDirect.conf" "$tmp/YSFBMDirect.conf"
else
  cp "$tmp/YSFBMDirect.conf.example" "$tmp/YSFBMDirect.conf"

  while [[ $call == '' ]]; do
    read -rp "Enter your callsign: " call </dev/tty
  done

  while [[ $password == '' ]]; do
    read -rsp "Enter your Brandmeister password: " password </dev/tty
  done

  sed -i "s|CALLSIGN|$(sed_escape "$call")|" "$tmp/YSFBMDirect.conf"
  sed -i "s|PASSWORD|$(sed_escape "$password")|" "$tmp/YSFBMDirect.conf"

  echo ""
  read -rp "Do you want to edit the Talk Group configuration [y/N]?" edit_tg </dev/tty
  while [[ $edit_tg != 'y' ]] && [[ $edit_tg != 'Y' ]] && [[ $edit_tg != 'n' ]] && [[ $edit_tg != 'N' ]] && [[ $edit_tg != '' ]]; do
    read -rp "Do you want to edit the Talk Group configuration [y/N]?" edit_tg </dev/tty
  done

  if [[ $edit_tg == 'y' ]] || [[ $edit_tg == 'Y' ]]; then
    editor "$tmp/YSFBMDirect.conf" </dev/tty
  else
    echo "You can edit it later in $DIR/YSFBMDirect.conf"
  fi
fi

# This also removes the files of the old Python version.
# BEGIN install files
# Remove everything except the configuration (this also removes the old Python
# files). The configuration is never deleted, so a failed copy cannot lose it.
mkdir -p "$DIR"
find "$DIR" -mindepth 1 -maxdepth 1 ! -name YSFBMDirect.conf -exec rm -rf {} +
cp "$tmp/ysfbmdirect" "$tmp/YSFBMDirect.conf.example" "$tmp/ysfbmdirect.service" "$DIR/"
[[ -f $DIR/YSFBMDirect.conf ]] || cp "$tmp/YSFBMDirect.conf" "$DIR/"
# END install files

cp "$DIR/ysfbmdirect.service" /etc/systemd/system/
systemctl daemon-reload
systemctl enable ysfbmdirect.service
systemctl start ysfbmdirect.service

ysf="01234;YSF-BM;YSF-BM;127.0.0.1;42002;001"
if ! grep -q "$ysf" /root/YSFHosts.txt; then
  echo "$ysf" >> /root/YSFHosts.txt
  /usr/local/sbin/HostFilesUpdate.sh
fi

echo "YSFBMDirect installed successfully"
