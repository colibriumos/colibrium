#!/usr/bin/env bash
set -euo pipefail
host=${1:?provide user@host}
ssh_opts=()
if [[ -n ${SSH_CONTROL_PATH:-} ]]; then
    ssh_opts=(-S "$SSH_CONTROL_PATH" -o BatchMode=yes)
fi

# Upload atomically so a partial transfer never replaces the executable.
ssh "${ssh_opts[@]}" "$host" '
    set -eu
    mkdir -p "$HOME/colibrium"
    cd "$HOME/colibrium"
    if systemctl is-active --quiet clbr-demo.service; then
        echo "Press Esc on the NUC before deploying again." >&2
        exit 1
    fi
    cat > colibrium.new
    chmod 755 colibrium.new
    mv colibrium.new colibrium
    : > display.log
' < target/release/colibrium

# openvt owns the temporary console and returns to the previous VT on exit.
# Drop privileges before invoking anything in the user account.
tty=-T
sudo="sudo -S -p ''"
if [[ -t 0 ]]; then
    tty=-t
    sudo=sudo
fi
ssh "${ssh_opts[@]}" "$tty" "$host" "
    set -eu
    $sudo systemd-run --unit=clbr-demo --collect --working-directory=\"\$HOME/colibrium\" \\
        /usr/bin/openvt -c 8 -s -w -- /usr/bin/setpriv \\
        --reuid=\"\$(id -u)\" --regid=\"\$(id -g)\" --groups=video \\
        /bin/sh -c 'exec ./colibrium 2>display.log'
    for i in {1..60}; do
        if test -s ~/colibrium/display.log; then break; fi
        sleep 0.2
    done
    cat ~/colibrium/display.log
    grep -q '^Displayed and verified' ~/colibrium/display.log &&
        test \"\$(cat /sys/class/tty/tty0/active)\" = tty8
"
