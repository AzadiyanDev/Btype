#!/bin/sh
set -e

# Refresh desktop launcher & icon caches so Btype appears immediately in app launchers.
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q /usr/share/applications || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi

# Grant the installing desktop user read access to /dev/input for Right Alt Push-to-Talk.
if [ -n "${SUDO_USER:-}" ] && [ "$SUDO_USER" != "root" ] && getent group input >/dev/null 2>&1; then
  if ! id -nG "$SUDO_USER" 2>/dev/null | tr ' ' '\n' | grep -qx input; then
    usermod -aG input "$SUDO_USER" || true
  fi
fi

# Enable ydotoold fallback daemon if available on the host (non-fatal).
if command -v systemctl >/dev/null 2>&1 && systemctl list-unit-files ydotoold.service >/dev/null 2>&1; then
  systemctl enable --now ydotoold.service >/dev/null 2>&1 || true
fi

exit 0
