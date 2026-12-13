#!/usr/bin/env python3
"""A USB device made on this computer, for remo's USB redirection checks
(docs/design/2026-12-03-camera-microphone-and-usb.md, 7): no hardware. The
kernel's dummy controller (dummy_hcd) is a USB host and a USB device joined
inside the machine; a configfs gadget on its device side has one FunctionFS
function, and this program answers for that function. The device then
appears on the host side as any device plugged in does: `lsusb` lists it,
the browser's WebUSB sees it, and a remote desktop can be handed it.

    sudo python3 tools/usb_gadget.py up [--user NAME]    build it (not connected yet)
    sudo python3 tools/usb_gadget.py serve [--alter WHAT]  connect it and answer, until stopped
    python3 tools/usb_gadget.py probe                    hold it to its rules through this
                                                         computer's own USB stack
    sudo python3 tools/usb_gadget.py down                take it all away again

Standard library only. `up` and `down` change the machine (modules, configfs,
a mount, a udev rule) and need root; `serve` writes the function's
descriptors and binds the gadget, and needs root too; `probe` runs as the
user the device was given to.

The device
----------

- VID 0x1209, PID 0x0001: pid.codes' test PID, for private testing
  (https://pid.codes/1209/0001/). Manufacturer "remo", product "remo test
  device", a serial number of its own, bcdDevice 1.00, USB 2.0.
- One configuration, one interface of vendor class 0xFF (WebUSB opens no
  interface of a protected class, and Windows binds no driver of its own to
  a vendor class), with three endpoints: bulk OUT, bulk IN and interrupt IN,
  in full- and high-speed descriptors (dummy_hcd connects at high speed).
- Microsoft OS 1.0 descriptors, so that Windows binds WinUSB by itself and a
  program finds the device by a GUID of its own: the string descriptor 0xEE
  ("MSFT100" and vendor code 0xCD, answered by the kernel's composite driver
  from the gadget's `os_desc`), an Extended Compat ID "WINUSB" for interface
  0, and the extended property DeviceInterfaceGUID (REG_SZ) naming
  {238a1e71-8400-4ee9-a97e-b6db8ecc2435}. REG_SZ and not the plural
  DeviceInterfaceGUIDs (REG_MULTI_SZ): the composite driver writes no
  REG_MULTI_SZ property and fails the whole request for one (fill_ext_prop
  in drivers/usb/gadget/composite.c), and WinUSB reads either.

What it answers
---------------

- **Bulk**: what is written to bulk OUT comes back on bulk IN with every byte
  XOR 0x5A. A looped answer (the bytes sent, unchanged) or a stale one (the
  bytes of another transfer) is then told from a right one. It is echoed a
  packet at a time, as it arrives, so a transfer of any length comes back
  whole; a zero-length packet is not echoed.
- **Interrupt IN**: each transfer is the next value of a counter, four bytes
  little-endian, from 1 when `serve` starts.
- **Vendor requests on endpoint 0**, to the interface (bmRequestType vendor,
  recipient interface, wIndex 0):

  - 0x01, IN: wLength bytes the device computes from wValue, byte i being
    (wValue + i) & 0xff;
  - 0x02, OUT: keeps its data, up to 4096 bytes;
  - 0x03, IN: answers what 0x02 kept, as much of it as wLength asks for.

  Any other request to the interface stalls.

`serve --alter WHAT` answers one of them wrong, for the checks that are to
see such a fault: `echo` XORs with 0x5B, `counter` counts in twos, `control`
adds one to every byte request 0x01 computes and to the first byte 0x03
answers.

The device node is given to the user who ran `up` (`--user` another): `up`
writes a udev rule into /run/udev/rules.d, which a reboot or `down` removes,
naming this device alone (its IDs and strings, on the dummy controller), so
that the harness's Chrome and `probe` reach it without root. The kernel
remakes the node at each connection, and the rule follows it there.

The pure parts are doctested (`make test_tools`). The function's
descriptors, as FunctionFS reads them (Documentation/usb/functionfs.rst,
include/uapi/linux/usb/functionfs.h):

    >>> blob = descriptors()
    >>> struct.unpack_from('<IIIIII', blob)
    (3, 203, 11, 4, 4, 2)
    >>> len(blob)
    203
    >>> interface_descriptor().hex(' ')
    '09 04 00 00 03 ff 00 00 01'
    >>> [d.hex(' ') for d in endpoints('high')]
    ['07 05 01 02 00 02 00', '07 05 82 02 00 02 00', '07 05 83 03 08 00 04']
    >>> [d.hex(' ') for d in endpoints('full')]
    ['07 05 01 02 40 00 00', '07 05 82 02 40 00 00', '07 05 83 03 08 00 01']

The Microsoft OS descriptors in it: the Extended Compat ID, then the
extended property, each behind its header (interface, dwLength, bcdVersion
1.00, wIndex 4 or 5, a count):

    >>> compat, prop = ms_os_descriptors()
    >>> compat[:11].hex(' '), compat[11:].hex(' ')
    ('00 23 00 00 00 00 01 04 00 01 00', '00 01 57 49 4e 55 53 42 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00')
    >>> prop[:11].hex(' ')
    '00 54 00 00 00 00 01 05 00 01 00'
    >>> struct.unpack_from('<IIH', prop, 11), prop[21:41]
    ((73, 1, 20), b'DeviceInterfaceGUID\\x00')
    >>> struct.unpack_from('<I', prop, 41), prop[45:]
    ((39,), b'{238a1e71-8400-4ee9-a97e-b6db8ecc2435}\\x00')

The interface's name, the one string the function brings:

    >>> strings()[16:].decode()
    '\\t\\x04remo test interface\\x00'

The echo, and the same with the fault the checks have to see:

    >>> echo(b'remo').hex(' ')
    '28 3f 37 35'
    >>> echo(echo(b'remo'))
    b'remo'
    >>> echo(b'remo', alter='echo').hex(' ')
    '29 3e 36 34'

The counter's transfers:

    >>> [counter_bytes(n).hex(' ') for n in (1, 2, 256)]
    ['01 00 00 00', '02 00 00 00', '00 01 00 00']
    >>> counter_step(), counter_step('counter')
    (1, 2)

What a request on endpoint 0 is answered with: data for an IN request,
data taken for an OUT one, or a stall:

    >>> control_answer(bytes.fromhex('c1 01 34 12 00 00 05 00'), b'')
    ('in', b'45678')
    >>> control_answer(bytes.fromhex('c1 01 fe 00 00 00 04 00'), b'')
    ('in', b'\\xfe\\xff\\x00\\x01')
    >>> control_answer(bytes.fromhex('c1 01 fe 00 00 00 04 00'), b'', alter='control')
    ('in', b'\\xff\\x00\\x01\\x02')
    >>> control_answer(bytes.fromhex('41 02 00 00 00 00 03 00'), b'')
    ('out', 3)
    >>> control_answer(bytes.fromhex('c1 03 00 00 00 00 08 00'), b'kept')
    ('in', b'kept')
    >>> control_answer(bytes.fromhex('c1 03 00 00 00 00 02 00'), b'kept', alter='control')
    ('in', b'le')
    >>> control_answer(bytes.fromhex('c1 04 00 00 00 00 08 00'), b'')
    ('stall', None)
    >>> control_answer(bytes.fromhex('c1 01 00 00 01 00 08 00'), b'')
    ('stall', None)
    >>> control_answer(bytes.fromhex('41 02 00 00 00 00 01 10'), b'')
    ('stall', None)

The udev rule `up` writes for a user:

    >>> print(udev_rule('someone'))  # doctest: +NORMALIZE_WHITESPACE
    SUBSYSTEM=="usb", ENV{DEVTYPE}=="usb_device", KERNELS=="dummy_hcd.*", ATTR{idVendor}=="1209",
    ATTR{idProduct}=="0001", ATTR{manufacturer}=="remo", ATTR{product}=="remo test device",
    OWNER="someone", MODE="0600"
"""

import argparse
import ctypes
import errno
import fcntl
import glob
import hashlib
import json
import os
import pwd
import queue
import signal
import struct
import subprocess
import sys
import threading
import time

VID, PID, BCD_DEVICE = 0x1209, 0x0001, 0x0100
MANUFACTURER, PRODUCT, SERIAL = "remo", "remo test device", "remo-test-0001"
INTERFACE_NAME = "remo test interface"
INTERFACE_GUID = "{238a1e71-8400-4ee9-a97e-b6db8ecc2435}"
# bMS_VendorCode of the MS OS string descriptor: the vendor request Windows
# reads the OS feature descriptors with. Any value but the device's own
# requests.
MS_VENDOR_CODE = 0xCD
# The vendor requests on endpoint 0, to the interface.
REQUEST_PATTERN, REQUEST_KEEP, REQUEST_KEPT = 0x01, 0x02, 0x03
KEEP_MAX = 4096
ECHO_KEY, ALTERED_ECHO_KEY = 0x5A, 0x5B
ALTERS = ("echo", "counter", "control")
# The endpoints as the descriptors name them; the controller gives each its
# real address when the gadget binds, which the host then reads in the
# descriptors it gets.
EP_BULK_OUT, EP_BULK_IN, EP_INTERRUPT_IN = 0x01, 0x82, 0x83
INTERRUPT_PACKET = 8

GADGET = "/sys/kernel/config/usb_gadget/remo-test"
FUNCTION = "ffs.remo"
STATE_DIR = "/run/remo-usb-gadget"
FFS_DIR = STATE_DIR + "/ffs"
STATE_FILE = STATE_DIR + "/state.json"
UDEV_RULE = "/run/udev/rules.d/70-remo-usb-gadget.rules"
MODULES = ("libcomposite", "dummy_hcd", "usb_f_fs")

# FunctionFS (include/uapi/linux/usb/functionfs.h).
FUNCTIONFS_DESCRIPTORS_MAGIC_V2, FUNCTIONFS_STRINGS_MAGIC = 3, 2
HAS_FS_DESC, HAS_HS_DESC, HAS_MS_OS_DESC = 1, 2, 8
(
    EVENT_BIND,
    EVENT_UNBIND,
    EVENT_ENABLE,
    EVENT_DISABLE,
    EVENT_SETUP,
    EVENT_SUSPEND,
    EVENT_RESUME,
) = range(7)
EVENT_NAMES = (
    "bind",
    "unbind",
    "enable",
    "disable",
    "setup",
    "suspend",
    "resume",
)
EVENT_SIZE = 12
# _IOR('g', 130, struct usb_endpoint_descriptor), the 9 bytes of an endpoint's
# descriptor.
FUNCTIONFS_ENDPOINT_DESC = (2 << 30) | (9 << 16) | (ord("g") << 8) | 130

# The kernel's own words for a transfer cut short by the host (a reset, the
# configuration taken away, the gadget unbound) or for a stall this program
# asked for: none is a fault here. EL2HLT and EBADFD are Linux's alone, so
# they are looked up by name: elsewhere, where the gadget cannot run, the
# module still imports, for its doctests and for the suite's checks.
TRANSIENT = {
    getattr(errno, name)
    for name in (
        "ESHUTDOWN",
        "ECONNRESET",
        "EIO",
        "ENODEV",
        "EAGAIN",
        "EINTR",
        "EL2HLT",
        "EIDRM",
        "EBADFD",
        "ENOENT",
        "EPIPE",
    )
    if hasattr(errno, name)
}


def endpoint(address, attributes, max_packet, interval):
    """A standard endpoint descriptor (USB 2.0, 9.6.6), seven bytes."""
    return struct.pack(
        "<BBBBHB", 7, 5, address, attributes, max_packet, interval
    )


def interface_descriptor():
    """The one interface (USB 2.0, 9.6.5): vendor class, three endpoints, its name string 1."""
    return struct.pack("<BBBBBBBBB", 9, 4, 0, 0, 3, 0xFF, 0x00, 0x00, 1)


def endpoints(speed):
    """The endpoints at `speed`: bulk OUT and IN, 64 bytes a packet at full speed and 512 at
    high (USB 2.0, 5.8.3); interrupt IN of 8 bytes every millisecond, an interval that is
    1 ms at full speed and 2^(4-1) microframes at high (9.6.6)."""
    bulk = 64 if speed == "full" else 512
    every = 1 if speed == "full" else 4
    return [
        endpoint(EP_BULK_OUT, 2, bulk, 0),
        endpoint(EP_BULK_IN, 2, bulk, 0),
        endpoint(EP_INTERRUPT_IN, 3, INTERRUPT_PACKET, every),
    ]


def os_header(interface, length, index, count):
    """The header FunctionFS puts before a Microsoft OS feature descriptor: the interface,
    dwLength, bcdVersion 1.00, wIndex (4 Extended Compat ID, 5 extended properties) and the
    count of what follows."""
    return struct.pack("<BIHHH", interface, length, 0x0100, index, count)


def ms_os_descriptors():
    """The Extended Compat ID "WINUSB" for interface 0, and the extended property
    DeviceInterfaceGUID (REG_SZ, type 1) on it. FunctionFS takes a property's name and value
    as single bytes ending in a NUL and hands them to the host in UTF-16 (f_fs.c), so their
    lengths here are in bytes of this encoding (Microsoft OS 1.0 Descriptors Specification,
    Extended Properties)."""
    compat = struct.pack("<BB8s8s6s", 0, 1, b"WINUSB", b"", b"")
    name, value = b"DeviceInterfaceGUID\0", INTERFACE_GUID.encode() + b"\0"
    prop = (
        struct.pack("<IIH", 14 + len(name) + len(value), 1, len(name))
        + name
        + struct.pack("<I", len(value))
        + value
    )
    return (
        os_header(0, 11 + len(compat), 4, 1) + compat,
        os_header(0, 11 + len(prop), 5, 1) + prop,
    )


def descriptors():
    """What is written first to the function's ep0: FunctionFS's v2 header (magic, length,
    flags), the counts of full-speed, high-speed and OS descriptors, then each list."""
    full = [interface_descriptor()] + endpoints("full")
    high = [interface_descriptor()] + endpoints("high")
    os_descs = ms_os_descriptors()
    body = (
        struct.pack("<III", len(full), len(high), len(os_descs))
        + b"".join(full)
        + b"".join(high)
        + b"".join(os_descs)
    )
    flags = HAS_FS_DESC | HAS_HS_DESC | HAS_MS_OS_DESC
    return (
        struct.pack(
            "<III", FUNCTIONFS_DESCRIPTORS_MAGIC_V2, 12 + len(body), flags
        )
        + body
    )


def strings():
    """What is written second: the function's one string, the interface's name, in US English
    (FunctionFS's strings header: magic, length, the count of strings and of languages)."""
    table = struct.pack("<H", 0x0409) + INTERFACE_NAME.encode() + b"\0"
    return (
        struct.pack("<IIII", FUNCTIONFS_STRINGS_MAGIC, 16 + len(table), 1, 1)
        + table
    )


def echo(data, alter=None):
    """What bulk IN answers to `data` written to bulk OUT: each byte XOR 0x5A, or with
    `alter='echo'` XOR 0x5B, a wrong answer."""
    key = ALTERED_ECHO_KEY if alter == "echo" else ECHO_KEY
    return bytes(b ^ key for b in data)


def counter_bytes(n):
    """The interrupt endpoint's transfer for the counter's value `n`."""
    return struct.pack("<I", n & 0xFFFFFFFF)


def counter_step(alter=None):
    """How far the counter moves a transfer: one, or with `alter='counter'` two."""
    return 2 if alter == "counter" else 1


def pattern(value, length, alter=None):
    """Request 0x01's answer: `length` bytes, byte i being (value + i) & 0xff, or one more
    with `alter='control'`."""
    shift = 1 if alter == "control" else 0
    return bytes((value + i + shift) & 0xFF for i in range(length))


def control_answer(setup, kept, alter=None):
    """What to do with the request `setup` (its eight bytes, USB 2.0 9.3) to the interface,
    `kept` being what request 0x02 last kept: ('in', the data), ('out', how much to take), or
    ('stall', None)."""
    request_type, request, value, index, length = struct.unpack(
        "<BBHHH", setup
    )
    vendor_to_interface = (request_type & 0x60) == 0x40 and (
        request_type & 0x1F
    ) == 1
    if not vendor_to_interface or index & 0xFF != 0:
        return ("stall", None)
    device_to_host = bool(request_type & 0x80)
    if request == REQUEST_PATTERN and device_to_host:
        return ("in", pattern(value, length, alter))
    if request == REQUEST_KEEP and not device_to_host and length <= KEEP_MAX:
        return ("out", length)
    if request == REQUEST_KEPT and device_to_host:
        answer = kept[:length]
        if alter == "control" and answer:
            answer = bytes([(answer[0] + 1) & 0xFF]) + answer[1:]
        return ("in", answer)
    return ("stall", None)


def udev_rule(user):
    """The rule that gives this device's node to `user`: its IDs and strings, on the dummy
    controller alone, so a real device of the same IDs on a real port is left as it is."""
    return (
        f'SUBSYSTEM=="usb", ENV{{DEVTYPE}}=="usb_device", KERNELS=="dummy_hcd.*", '
        f'ATTR{{idVendor}}=="{VID:04x}", ATTR{{idProduct}}=="{PID:04x}", '
        f'ATTR{{manufacturer}}=="{MANUFACTURER}", ATTR{{product}}=="{PRODUCT}", '
        f'OWNER="{user}", MODE="0600"'
    )


# -----------------------------------------------------------------------------
# The machine: modules, configfs, the FunctionFS mount and the udev rule.


def say(text):
    print(f"usb_gadget: {text}", flush=True)


def write(path, value):
    with open(path, "w") as f:
        f.write(value)


def read_state():
    try:
        with open(STATE_FILE) as f:
            return json.load(f)
    except (OSError, ValueError):
        return {}


def write_state(state):
    os.makedirs(STATE_DIR, mode=0o755, exist_ok=True)
    with open(STATE_FILE, "w") as f:
        json.dump(state, f)


def module_loaded(name):
    return os.path.isdir(f"/sys/module/{name}")


def dummy_udc():
    """The dummy controller's device side, by its name in /sys/class/udc, or None."""
    names = sorted(
        os.path.basename(p) for p in glob.glob("/sys/class/udc/dummy_udc.*")
    )
    return names[0] if names else None


def need_root(what):
    if os.geteuid() != 0:
        sys.exit(
            f"usb_gadget: {what} needs root: sudo python3 {sys.argv[0]} {what}"
        )


def up(user):
    """Build the gadget, not yet bound: `serve` writes its function's descriptors and binds it."""
    need_root("up")
    if os.path.isdir(GADGET):
        sys.exit(
            f"usb_gadget: {GADGET} is there already ({sys.argv[0]} down takes it away)"
        )
    try:
        pwd.getpwnam(user)
    except KeyError:
        sys.exit(f"usb_gadget: no user {user!r} to give the device to")
    state = {"loaded": [], "user": user}
    write_state(state)
    for name in MODULES:
        if not module_loaded(name):
            subprocess.run(["modprobe", name], check=True)
            state["loaded"].append(name)
            write_state(state)
    for _ in range(50):
        if dummy_udc():
            break
        time.sleep(0.1)
    else:
        sys.exit(
            "usb_gadget: dummy_hcd gave no device controller in /sys/class/udc"
        )
    os.makedirs(GADGET)
    write(f"{GADGET}/idVendor", f"0x{VID:04x}")
    write(f"{GADGET}/idProduct", f"0x{PID:04x}")
    write(f"{GADGET}/bcdDevice", f"0x{BCD_DEVICE:04x}")
    write(f"{GADGET}/bcdUSB", "0x0200")
    os.makedirs(f"{GADGET}/strings/0x409")
    write(f"{GADGET}/strings/0x409/manufacturer", MANUFACTURER)
    write(f"{GADGET}/strings/0x409/product", PRODUCT)
    write(f"{GADGET}/strings/0x409/serialnumber", SERIAL)
    os.makedirs(f"{GADGET}/configs/c.1/strings/0x409")
    write(f"{GADGET}/configs/c.1/strings/0x409/configuration", "remo test")
    write(f"{GADGET}/configs/c.1/MaxPower", "100")
    os.makedirs(f"{GADGET}/functions/{FUNCTION}")
    os.symlink(
        f"{GADGET}/functions/{FUNCTION}", f"{GADGET}/configs/c.1/{FUNCTION}"
    )
    # The MS OS string descriptor and the vendor request it names are the
    # composite driver's to answer, from these, for the configuration linked
    # here.
    write(f"{GADGET}/os_desc/use", "1")
    write(f"{GADGET}/os_desc/b_vendor_code", f"0x{MS_VENDOR_CODE:02x}")
    write(f"{GADGET}/os_desc/qw_sign", "MSFT100")
    os.symlink(f"{GADGET}/configs/c.1", f"{GADGET}/os_desc/c.1")
    os.makedirs(FFS_DIR, exist_ok=True)
    subprocess.run(
        ["mount", "-t", "functionfs", FUNCTION.split(".", 1)[1], FFS_DIR],
        check=True,
    )
    state["mounted"] = True
    write_state(state)
    os.makedirs(os.path.dirname(UDEV_RULE), exist_ok=True)
    write(
        UDEV_RULE,
        "# remo: the test device of tools/usb_gadget.py, for its user alone\n"
        + udev_rule(user)
        + "\n",
    )
    subprocess.run(["udevadm", "control", "--reload-rules"], check=True)
    say(
        f"built {GADGET}, its node to be {user}'s; `sudo python3 {sys.argv[0]} serve` connects it"
    )


def down():
    """Everything `up` made taken away, a `serve` still running stopped first, and the modules
    `up` loaded unloaded."""
    need_root("down")
    state = read_state()
    pid = state.get("serving")
    if pid:
        try:
            os.kill(pid, signal.SIGTERM)
            for _ in range(50):
                os.kill(pid, 0)
                time.sleep(0.1)
        except ProcessLookupError:
            pass
    if os.path.isdir(GADGET):
        try:
            if open(f"{GADGET}/UDC").read().strip():
                write(f"{GADGET}/UDC", "\n")
        except OSError:
            pass
    if os.path.ismount(FFS_DIR):
        subprocess.run(["umount", FFS_DIR], check=False)
    for link in (f"{GADGET}/os_desc/c.1", f"{GADGET}/configs/c.1/{FUNCTION}"):
        if os.path.islink(link):
            os.unlink(link)
    for directory in (
        f"{GADGET}/configs/c.1/strings/0x409",
        f"{GADGET}/configs/c.1",
        f"{GADGET}/functions/{FUNCTION}",
        f"{GADGET}/strings/0x409",
        GADGET,
    ):
        if os.path.isdir(directory):
            os.rmdir(directory)
    if os.path.exists(UDEV_RULE):
        os.unlink(UDEV_RULE)
        subprocess.run(["udevadm", "control", "--reload-rules"], check=False)
    for name in reversed(state.get("loaded", [])):
        subprocess.run(["modprobe", "-r", name], check=False)
    for path in (FFS_DIR, STATE_FILE):
        try:
            os.rmdir(path) if os.path.isdir(path) else os.unlink(path)
        except OSError:
            pass
    try:
        os.rmdir(STATE_DIR)
    except OSError:
        pass
    say("taken away")


# -----------------------------------------------------------------------------
# Serving the function.


class Function:
    """The function's endpoints and what it keeps between requests."""

    def __init__(self, alter):
        self.alter = alter
        self.kept = b""
        self.enabled = threading.Event()
        # Echoes waiting for the host to read them, each with the connection it
        # belongs to: a reset or a new configuration starts a new one, and what
        # the old one left is dropped.
        self.echoes = queue.Queue()
        self.connection = 0
        self.counts = {"echoed": 0, "counted": 0, "requests": 0, "stalls": 0}

    def connected(self, enabled):
        self.connection += 1
        if enabled:
            self.enabled.set()
        else:
            self.enabled.clear()

    def packet(self, fd, fallback):
        """The endpoint's max packet size as the controller set it, once enabled."""
        buf = bytearray(9)
        try:
            fcntl.ioctl(fd, FUNCTIONFS_ENDPOINT_DESC, buf)
            return struct.unpack_from("<H", buf, 4)[0] or fallback
        except OSError:
            return fallback

    def read_loop(self, out_fd):
        """Bulk OUT a packet at a time. Reading goes on while an echo waits to be read: a host
        writes the whole of a transfer before it reads the answer, and a device that stopped
        taking packets until its first echo was read would hold that write for ever."""
        while True:
            self.enabled.wait()
            try:
                data = os.read(out_fd, self.packet(out_fd, 512))
                if data:
                    self.echoes.put((self.connection, echo(data, self.alter)))
            except OSError as e:
                if e.errno not in TRANSIENT:
                    raise
                time.sleep(0.02)

    def echo_loop(self, in_fd):
        """Each packet's echo on bulk IN, in the order the packets came."""
        while True:
            connection, data = self.echoes.get()
            if connection != self.connection:
                continue
            try:
                os.write(in_fd, data)
                self.counts["echoed"] += len(data)
            except OSError as e:
                if e.errno not in TRANSIENT:
                    raise

    def counter_loop(self, fd):
        n = 1
        while True:
            self.enabled.wait()
            try:
                os.write(fd, counter_bytes(n))
                n += counter_step(self.alter)
                self.counts["counted"] += 1
            except OSError as e:
                if e.errno not in TRANSIENT:
                    raise
                time.sleep(0.02)

    def setup(self, ep0, raw):
        """One request on ep0: its data stage done here, or a stall. FunctionFS takes a read in
        the wrong direction (or a write, for an OUT request) as the stall."""
        self.counts["requests"] += 1
        what, data = control_answer(raw, self.kept, self.alter)
        device_to_host = bool(raw[0] & 0x80)
        try:
            if what == "in":
                os.write(ep0, data)
            elif what == "out":
                self.kept = os.read(ep0, data)
            else:
                self.counts["stalls"] += 1
                if device_to_host:
                    os.read(ep0, 0)
                else:
                    os.write(ep0, b"")
        except OSError as e:
            if e.errno not in TRANSIENT:
                raise


def bind(udc):
    write(f"{GADGET}/UDC", udc)


def serve(alter):
    need_root("serve")
    if not os.path.ismount(FFS_DIR):
        sys.exit(
            f"usb_gadget: nothing to serve: `sudo python3 {sys.argv[0]} up` builds the device first"
        )
    udc = dummy_udc()
    if not udc:
        sys.exit(
            "usb_gadget: no dummy device controller (dummy_hcd not loaded?)"
        )
    serving = read_state().get("serving")
    if serving:
        try:
            os.kill(serving, 0)
            sys.exit(
                f"usb_gadget: process {serving} serves the device already"
            )
        except ProcessLookupError:
            pass
    function = Function(alter)
    ep0 = os.open(f"{FFS_DIR}/ep0", os.O_RDWR)
    os.write(ep0, descriptors())
    os.write(ep0, strings())
    # FunctionFS names the endpoint files in the order of the descriptors.
    out_fd = os.open(f"{FFS_DIR}/ep1", os.O_RDWR)
    in_fd = os.open(f"{FFS_DIR}/ep2", os.O_RDWR)
    interrupt_fd = os.open(f"{FFS_DIR}/ep3", os.O_RDWR)
    threading.Thread(
        target=function.read_loop, args=(out_fd,), daemon=True
    ).start()
    threading.Thread(
        target=function.echo_loop, args=(in_fd,), daemon=True
    ).start()
    threading.Thread(
        target=function.counter_loop, args=(interrupt_fd,), daemon=True
    ).start()

    def stop(*_):
        raise SystemExit(0)

    signal.signal(signal.SIGTERM, stop)
    signal.signal(signal.SIGINT, stop)
    state = read_state()
    state["serving"] = os.getpid()
    write_state(state)
    bind(udc)
    say(
        f"connected on {udc}" + (f", answering {alter} wrong" if alter else "")
    )
    try:
        while True:
            events = os.read(ep0, EVENT_SIZE * 4)
            for at in range(0, len(events) - EVENT_SIZE + 1, EVENT_SIZE):
                kind = events[at + 8]
                if kind == EVENT_SETUP:
                    function.setup(ep0, events[at : at + 8])
                    continue
                if kind == EVENT_ENABLE:
                    function.connected(True)
                elif kind in (EVENT_DISABLE, EVENT_UNBIND):
                    function.connected(False)
                say(
                    EVENT_NAMES[kind]
                    if kind < len(EVENT_NAMES)
                    else f"event {kind}"
                )
    finally:
        try:
            write(f"{GADGET}/UDC", "\n")
        except OSError:
            pass
        state = read_state()
        state.pop("serving", None)
        write_state(state)
        say(
            "disconnected; {echoed} bytes echoed, {counted} counts, {requests} requests ({stalls} stalled)".format(
                **function.counts
            )
        )
        os.close(ep0)


# -----------------------------------------------------------------------------
# The probe: the device held to its rules through this computer's own USB stack
# (usbfs), as the user it was given to.


class CtrlTransfer(ctypes.Structure):
    """struct usbdevfs_ctrltransfer (include/uapi/linux/usbdevice_fs.h)."""

    _fields_ = [
        ("bRequestType", ctypes.c_uint8),
        ("bRequest", ctypes.c_uint8),
        ("wValue", ctypes.c_uint16),
        ("wIndex", ctypes.c_uint16),
        ("wLength", ctypes.c_uint16),
        ("timeout", ctypes.c_uint32),
        ("data", ctypes.c_void_p),
    ]


class BulkTransfer(ctypes.Structure):
    """struct usbdevfs_bulktransfer: also how usbfs runs an interrupt transfer."""

    _fields_ = [
        ("ep", ctypes.c_uint),
        ("len", ctypes.c_uint),
        ("timeout", ctypes.c_uint),
        ("data", ctypes.c_void_p),
    ]


def _iowr(nr, size):
    return (3 << 30) | (size << 16) | (ord("U") << 8) | nr


def _ior(nr, size):
    return (2 << 30) | (size << 16) | (ord("U") << 8) | nr


USBDEVFS_CONTROL = _iowr(0, ctypes.sizeof(CtrlTransfer))
USBDEVFS_BULK = _iowr(2, ctypes.sizeof(BulkTransfer))
USBDEVFS_CLAIMINTERFACE = _ior(15, 4)
USBDEVFS_RELEASEINTERFACE = _ior(16, 4)


def find_device():
    """The device's (bus, device number, sysfs path), or None while it is not connected."""
    for path in glob.glob("/sys/bus/usb/devices/*"):
        try:
            ids = [
                open(f"{path}/{name}").read().strip()
                for name in ("idVendor", "idProduct", "manufacturer")
            ]
            if ids == [f"{VID:04x}", f"{PID:04x}", MANUFACTURER]:
                return (
                    int(open(f"{path}/busnum").read()),
                    int(open(f"{path}/devnum").read()),
                    path,
                )
        except (OSError, ValueError):
            continue
    return None


def device_node(found):
    return f"/dev/bus/usb/{found[0]:03d}/{found[1]:03d}"


def interface_endpoints(raw):
    """The endpoints of interface 0 in the descriptors usbfs reads back (the device descriptor,
    then each configuration's): {(type, direction): (address, max packet)}."""
    found, at, in_interface = {}, 0, False
    while at + 2 <= len(raw):
        length, kind = raw[at], raw[at + 1]
        if length < 2:
            break
        if kind == 4:
            in_interface = raw[at + 2] == 0
        elif kind == 5 and in_interface and length >= 7:
            address, attributes, packet = (
                raw[at + 2],
                raw[at + 3],
                struct.unpack_from("<H", raw, at + 4)[0],
            )
            found[
                (
                    {2: "bulk", 3: "interrupt"}.get(attributes & 3, "other"),
                    "in" if address & 0x80 else "out",
                )
            ] = (address, packet & 0x7FF)
        at += length
    return found


def control(
    fd, request_type, request, value, index, data_or_length, timeout_ms=2000
):
    """One control transfer: the bytes read for an IN request, the count written for an OUT."""
    if request_type & 0x80:
        buf = ctypes.create_string_buffer(data_or_length)
        length = data_or_length
    else:
        buf = ctypes.create_string_buffer(
            bytes(data_or_length), len(data_or_length)
        )
        length = len(data_or_length)
    transfer = CtrlTransfer(
        request_type,
        request,
        value,
        index,
        length,
        timeout_ms,
        ctypes.cast(buf, ctypes.c_void_p),
    )
    n = fcntl.ioctl(fd, USBDEVFS_CONTROL, transfer)
    return buf.raw[:n] if request_type & 0x80 else n


def transfer(fd, address, data_or_length, timeout_ms=2000):
    """One bulk or interrupt transfer: the bytes read from an IN endpoint, the count written to
    an OUT one."""
    if address & 0x80:
        buf = ctypes.create_string_buffer(data_or_length)
        length = data_or_length
    else:
        buf = ctypes.create_string_buffer(
            bytes(data_or_length), len(data_or_length)
        )
        length = len(data_or_length)
    t = BulkTransfer(
        address, length, timeout_ms, ctypes.cast(buf, ctypes.c_void_p)
    )
    n = fcntl.ioctl(fd, USBDEVFS_BULK, t)
    return buf.raw[:n] if address & 0x80 else n


def payload(index, length):
    """The bytes the checks send in their transfer `index` of `length`: byte i is
    (i * 7 + index * 13 + 1) & 0xff, written the same way in the guest's program
    (tools/suite/usb_guest.ps1).

    >>> payload(0, 4).hex(' '), payload(2, 3).hex(' ')
    ('01 08 0f 16', '1b 22 29')
    """
    return bytes((i * 7 + index * 13 + 1) & 0xFF for i in range(length))


# The checks' transfers: the lengths written to bulk OUT (one byte, a short
# packet, a full high-speed packet, several packets and a short one, many), the
# wValue and length of request 0x01, and the length kept by 0x02 and read back
# by 0x03.
ECHO_LENGTHS = (1, 100, 512, 1000, 4000)
PATTERN_VALUE, PATTERN_LENGTH = 0x1234, 64
KEEP_LENGTH = 40
COUNTS = 3


def sha(data):
    return hashlib.sha256(data).hexdigest()


def expected(alter=None):
    """What a right device answers the checks' transfers: each echo's and each control
    answer's length and SHA-256. The guest's program says the same of what it got.

    >>> e = expected()
    >>> [n for n, _ in e['echo']]
    [1, 100, 512, 1000, 4000]
    >>> e['pattern'][0], e['kept'][0]
    (64, 40)
    >>> expected('echo')['echo'][1] != e['echo'][1], expected('control')['kept'] != e['kept']
    (True, True)
    """
    kept = payload(100, KEEP_LENGTH)
    answer = control_answer(
        struct.pack("<BBHHH", 0xC1, REQUEST_KEPT, 0, 0, KEEP_LENGTH),
        kept,
        alter,
    )[1]
    return {
        "echo": [
            (n, sha(echo(payload(i, n), alter)))
            for i, n in enumerate(ECHO_LENGTHS)
        ],
        "pattern": (
            PATTERN_LENGTH,
            sha(pattern(PATTERN_VALUE, PATTERN_LENGTH, alter)),
        ),
        "kept": (len(answer), sha(answer)),
    }


def counter_faults(values):
    """What is wrong with the counter's values read one after another: each the one before and
    one more.

    >>> counter_faults([7, 8, 9]), counter_faults([1, 3, 5]), counter_faults([4]), counter_faults([2, 2, 2])
    ([], ['the counter went 1, 3, 5 where it counts by one'], ['the counter was read 1 time of 3'], ['the counter went 2, 2, 2 where it counts by one'])
    """
    if len(values) < COUNTS:
        return [
            f"the counter was read {len(values)} time{'' if len(values) == 1 else 's'} of {COUNTS}"
        ]
    if any(b != a + 1 for a, b in zip(values, values[1:])):
        return [
            "the counter went {} where it counts by one".format(
                ", ".join(map(str, values))
            )
        ]
    return []


def answer_faults(got, want=None):
    """What is wrong with what a device answered the checks' transfers, `got` in the shape
    `expected()` gives, with 'counter' the values read: a list of faults, empty when every
    answer is right.

    >>> right = dict(expected(), counter=[5, 6, 7])
    >>> answer_faults(right)
    []
    >>> answer_faults(dict(expected('echo'), counter=[5, 6, 7]))[0]
    'bulk: the echo of 1 byte is not each byte XOR 0x5A'
    >>> answer_faults(dict(right, echo=right['echo'][:2]))
    ['bulk: 2 echoes of 5']
    >>> answer_faults(dict(right, pattern=(63, right['pattern'][1])))
    ['control: request 0x01 answered 63 bytes that are not the 64 computed from wValue 0x1234']
    """
    want = want or expected()
    faults = []
    if len(got.get("echo") or []) != len(want["echo"]):
        faults.append(
            f"bulk: {len(got.get('echo') or [])} echoes of {len(want['echo'])}"
        )
    else:
        for (n, digest), (wn, wdigest) in zip(got["echo"], want["echo"]):
            if (n, digest) != (wn, wdigest):
                faults.append(
                    f"bulk: the echo of {wn} byte{'' if wn == 1 else 's'} is not each byte XOR 0x5A"
                    + (f" (it was {n} bytes)" if n != wn else "")
                )
    if tuple(got.get("pattern") or ()) != tuple(want["pattern"]):
        n = (got.get("pattern") or [None])[0]
        faults.append(
            f"control: request 0x01 answered {n} bytes that are not the {want['pattern'][0]} "
            f"computed from wValue 0x{PATTERN_VALUE:04x}"
        )
    if tuple(got.get("kept") or ()) != tuple(want["kept"]):
        n = (got.get("kept") or [None])[0]
        faults.append(
            f"control: request 0x03 answered {n} bytes that are not the {want['kept'][0]} "
            "request 0x02 kept"
        )
    faults += counter_faults(list(got.get("counter") or []))
    return faults


def probe_answers(found):
    """The checks' transfers run against the device `found` (find_device's answer) through usbfs,
    as its user: (what it answered, the faults in it). Raises OSError where the device cannot be
    opened or a transfer fails outright."""
    node = device_node(found)
    fd = os.open(node, os.O_RDWR)
    report = {"node": node}
    try:
        eps = interface_endpoints(os.read(fd, 4096))
        report["endpoints"] = {
            f"{t} {d}": f"0x{a:02x}, {p} bytes"
            for (t, d), (a, p) in eps.items()
        }
        fcntl.ioctl(fd, USBDEVFS_CLAIMINTERFACE, struct.pack("<I", 0))
        # Microsoft's OS descriptors, as Windows reads them: the string 0xEE,
        # the Extended Compat ID with the vendor code it names (recipient
        # device, wIndex 4), and the extended properties (recipient interface,
        # wIndex 5).
        os_string = control(fd, 0x80, 6, 0x03EE, 0, 18)
        report["os_string"] = (
            os_string[2:16].decode("utf-16-le", "replace")
            + f", vendor code 0x{os_string[16]:02x}"
        )
        compat = control(fd, 0xC0, os_string[16], 0, 4, 40)
        report["compat_id"] = (
            compat[18:26].rstrip(b"\0").decode("ascii", "replace")
        )
        props = control(fd, 0xC1, os_string[16], 0, 5, 256)
        name_length = struct.unpack_from("<H", props, 18)[0]
        name = (
            props[20 : 20 + name_length]
            .decode("utf-16-le", "replace")
            .rstrip("\0")
        )
        value_length = struct.unpack_from("<I", props, 20 + name_length)[0]
        value = (
            props[24 + name_length : 24 + name_length + value_length]
            .decode("utf-16-le", "replace")
            .rstrip("\0")
        )
        report["property"] = f"{name} = {value}"
        got = {"pattern": None, "kept": None, "echo": [], "counter": []}
        answer = control(
            fd, 0xC1, REQUEST_PATTERN, PATTERN_VALUE, 0, PATTERN_LENGTH
        )
        got["pattern"] = (len(answer), sha(answer))
        control(fd, 0x41, REQUEST_KEEP, 0, 0, payload(100, KEEP_LENGTH))
        answer = control(fd, 0xC1, REQUEST_KEPT, 0, 0, KEEP_LENGTH)
        got["kept"] = (len(answer), sha(answer))
        out_ep, in_ep = eps[("bulk", "out")][0], eps[("bulk", "in")][0]
        # An echo another program left unread would be taken for this one's.
        report["left_unread"] = 0
        while True:
            try:
                report["left_unread"] += len(transfer(fd, in_ep, 512, 200))
            except TimeoutError:
                break
        for i, n in enumerate(ECHO_LENGTHS):
            transfer(fd, out_ep, payload(i, n))
            back = b""
            while len(back) < n:
                piece = transfer(fd, in_ep, n - len(back))
                if not piece:
                    break
                back += piece
            got["echo"].append((len(back), sha(back)))
        interrupt_ep = eps[("interrupt", "in")][0]
        for _ in range(COUNTS):
            got["counter"].append(
                struct.unpack(
                    "<I", transfer(fd, interrupt_ep, INTERRUPT_PACKET)[:4]
                )[0]
            )
        report["counter"] = got["counter"]
        faults = answer_faults(got)
        if report["compat_id"] != "WINUSB":
            faults.append(
                f"the Extended Compat ID is {report['compat_id']!r}, not WINUSB"
            )
        if report["property"] != f"DeviceInterfaceGUID = {INTERFACE_GUID}":
            faults.append(f"the extended property is {report['property']!r}")
        report["faults"] = faults
        fcntl.ioctl(fd, USBDEVFS_RELEASEINTERFACE, struct.pack("<I", 0))
    finally:
        os.close(fd)
    return report, faults


def probe():
    """Run the checks' transfers against the device through usbfs and say what it answered:
    exit status 0 when every answer is right."""
    found = find_device()
    if not found:
        sys.exit(
            "usb_gadget: no device 1209:0001 of remo connected (sudo ... serve connects it)"
        )
    try:
        report, faults = probe_answers(found)
    except PermissionError:
        sys.exit(
            f"usb_gadget: {device_node(found)} is not this user's (up gives it to the user who ran it)"
        )
    print(json.dumps(report, indent=1))
    print("pass" if not faults else "FAIL")
    return 0 if not faults else 1


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = ap.add_subparsers(dest="what", required=True)
    u = sub.add_parser("up", help="build the gadget (root)")
    u.add_argument(
        "--user",
        default=os.environ.get("SUDO_USER"),
        help="the user the device node is given to (the one who ran sudo)",
    )
    s = sub.add_parser(
        "serve",
        help="connect the device and answer for it, until stopped (root)",
    )
    s.add_argument(
        "--alter",
        choices=ALTERS,
        help="answer this wrong: the fault a check has to see",
    )
    sub.add_parser("down", help="take everything away again (root)")
    sub.add_parser(
        "probe", help="hold the device to its rules through usbfs, as its user"
    )
    args = ap.parse_args()
    if args.what == "up":
        if not args.user:
            ap.error(
                "--user: whose the device is to be (run through sudo, or name one)"
            )
        up(args.user)
    elif args.what == "serve":
        serve(args.alter)
    elif args.what == "down":
        down()
    else:
        return probe()
    return 0


if __name__ == "__main__":
    sys.exit(main())
