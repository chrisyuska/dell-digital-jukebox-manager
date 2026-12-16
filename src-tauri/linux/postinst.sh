#!/bin/sh
# Apply the Dell DJ udev rule now, so a player that's already plugged in works without a reboot
set -e
if command -v udevadm >/dev/null 2>&1; then
  udevadm control --reload-rules || true
  udevadm trigger --subsystem-match=usb --attr-match=idVendor=041e || true
fi
exit 0
