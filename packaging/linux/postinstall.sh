#!/bin/sh
# Lets the udev rule act at once, also on a device that is already plugged in.
# A replug does the same, so a failure here must not fail the installation.
udevadm control --reload-rules 2>/dev/null &&
    udevadm trigger --subsystem-match=usb --attr-match=idVendor=2708 2>/dev/null
exit 0
