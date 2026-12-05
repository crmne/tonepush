#!/bin/sh
# Runs after the package installs or upgrades. The udev rule it installs
# lets TonePush reach the pedal without root: reload the rules so a pedal
# plugged in from now on gets them. It prints nothing.
if command -v udevadm >/dev/null 2>&1; then
  udevadm control --reload-rules >/dev/null 2>&1 || :
  udevadm trigger --subsystem-match=usb >/dev/null 2>&1 || :
fi
exit 0
