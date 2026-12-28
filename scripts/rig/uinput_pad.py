"""A gamepad that is not there, on Linux: made through /dev/uinput, it
is to the system an Xbox 360 pad as the kernel's own driver (xpad)
presents one, with the same name, numbers, buttons and axes. Python's
own library only.

    pad = Pad()             # plugged in
    pad.key(BTN_A, 1)       # a button goes down
    pad.axis(ABS_X, 32767)  # the left stick, pushed right
    pad.close()             # pulled out
"""

import fcntl
import os
import struct

EV_SYN, EV_KEY, EV_ABS = 0, 1, 3

# The kernel's names (linux/input-event-codes.h). An Xbox pad's X is
# the kernel's BTN_NORTH and its Y the kernel's BTN_WEST: the driver's
# old mix-up, which the engine's pad table puts right.
BTN_A, BTN_B, BTN_X, BTN_Y = 0x130, 0x131, 0x133, 0x134
BTN_TL, BTN_TR = 0x136, 0x137
BTN_SELECT, BTN_START, BTN_MODE = 0x13A, 0x13B, 0x13C
BTN_THUMBL, BTN_THUMBR = 0x13D, 0x13E
ABS_X, ABS_Y, ABS_Z, ABS_RX, ABS_RY, ABS_RZ = 0, 1, 2, 3, 4, 5
ABS_HAT0X, ABS_HAT0Y = 0x10, 0x11

BUTTONS = [BTN_A, BTN_B, BTN_X, BTN_Y, BTN_TL, BTN_TR, BTN_SELECT, BTN_START]
BUTTONS += [BTN_MODE, BTN_THUMBL, BTN_THUMBR]
# code: (least, most, fuzz, flat), as xpad sets them.
AXES = {
    ABS_X: (-32768, 32767, 16, 128),
    ABS_Y: (-32768, 32767, 16, 128),
    ABS_RX: (-32768, 32767, 16, 128),
    ABS_RY: (-32768, 32767, 16, 128),
    ABS_Z: (0, 255, 0, 0),
    ABS_RZ: (0, 255, 0, 0),
    ABS_HAT0X: (-1, 1, 0, 0),
    ABS_HAT0Y: (-1, 1, 0, 0),
}

# linux/uinput.h.
UI_DEV_CREATE, UI_DEV_DESTROY = 0x5501, 0x5502
UI_DEV_SETUP, UI_ABS_SETUP = 0x405C5503, 0x401C5504
UI_SET_EVBIT, UI_SET_KEYBIT, UI_SET_ABSBIT = 0x40045564, 0x40045565, 0x40045567
UI_GET_SYSNAME_64 = 0x8040552C
BUS_USB = 0x03


class Pad:
    def __init__(self, name="Microsoft X-Box 360 pad"):
        self.fd = os.open("/dev/uinput", os.O_WRONLY | os.O_NONBLOCK)
        fcntl.ioctl(self.fd, UI_SET_EVBIT, EV_KEY)
        for code in BUTTONS:
            fcntl.ioctl(self.fd, UI_SET_KEYBIT, code)
        fcntl.ioctl(self.fd, UI_SET_EVBIT, EV_ABS)
        for code, (least, most, fuzz, flat) in AXES.items():
            fcntl.ioctl(self.fd, UI_SET_ABSBIT, code)
            setup = struct.pack("=H2xiiiiii", code, 0, least, most, fuzz, flat, 0)
            fcntl.ioctl(self.fd, UI_ABS_SETUP, setup)
        # Microsoft's Xbox 360 pad, version 1.14: what xpad reports.
        setup = struct.pack("=HHHH80sI", BUS_USB, 0x045E, 0x028E, 0x0114, name.encode(), 0)
        fcntl.ioctl(self.fd, UI_DEV_SETUP, setup)
        fcntl.ioctl(self.fd, UI_DEV_CREATE)

    def where(self):
        """Its folder under /sys, for a message when nothing sees it."""
        try:
            name = fcntl.ioctl(self.fd, UI_GET_SYSNAME_64, bytes(64))
            return "/sys/devices/virtual/input/" + name.split(b"\0")[0].decode()
        except OSError as e:
            return f"(unknown: {e})"

    def _send(self, kind, code, value):
        os.write(self.fd, struct.pack("@llHHi", 0, 0, kind, code, value))

    def key(self, code, down):
        self._send(EV_KEY, code, 1 if down else 0)
        self._send(EV_SYN, 0, 0)

    def axis(self, code, value):
        self._send(EV_ABS, code, value)
        self._send(EV_SYN, 0, 0)

    def close(self):
        if self.fd is not None:
            try:
                fcntl.ioctl(self.fd, UI_DEV_DESTROY)
            finally:
                os.close(self.fd)
                self.fd = None
