# remo's usb check, the guest's side (tools/suite/live_usb.py): the test device of
# tools/usb_gadget.py as this Windows session has it, handed over by the page through RemoteFX USB
# redirection (MS-RDPEUSB), and what it answers when a program here uses it through WinUSB.
#
# Run in a Windows guest, as the account whose session has the device or as SYSTEM, by whatever
# the caller has for running a script there (the lab: its own lab_suite.sh usb-read). One
# line each, KIND|..., on standard output or to -Out:
#
#   device|INSTANCE|STATUS|CLASS|SERVICE|INF|PARENT     each present device 1209:0001
#   ids|HARDWARE IDS;...|COMPATIBLE IDS;...
#   opened|DEVICE PATH                                  the device interface WinUSB gave it
#   pipe|ID|TYPE|MAX PACKET
#   pattern|LENGTH|SHA256                               vendor request 0x01, wValue 0x1234
#   kept|LENGTH|SHA256                                  request 0x02's data read back by 0x03
#   echo|LENGTH|SHA256                                  each bulk transfer's answer
#   counter|N,N,N                                       three interrupt transfers
#   installed|WHAT                                      with -InstallWinUsb, what it installed
#   error|WHAT
#
# What it sends is computed as tools/usb_gadget.py's payload() computes it: byte i of transfer k is
# (i * 7 + k * 13 + 1) & 0xff. Only hashes and lengths of what comes back are said: the check
# holds them to what the device computes, and a device's bytes are said nowhere else.
#
# -InstallWinUsb installs Windows' own WinUSB driver (winusb.inf's "WinUsb Device") on a device that
# came with none, as Device Manager's "Let me pick from a list of available drivers" does, and says
# so. The Remote Desktop USB hub gives a redirected device the IDs the client sent and reads no
# Microsoft OS descriptor, so WinUSB binds by itself only where the client's compatible IDs name
# USB\MS_COMP_WINUSB, as a Windows client's do: this is for measuring the rest where it does not.
param([string]$Out, [int]$WaitSeconds = 30, [switch]$InstallWinUsb)

$ErrorActionPreference = 'Stop'
$lines = New-Object System.Collections.Generic.List[string]
function Say([string]$line) { $lines.Add($line) }

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using Microsoft.Win32.SafeHandles;

public static class RemoUsbGuest {
    [StructLayout(LayoutKind.Sequential)]
    struct SP_DEVICE_INTERFACE_DATA { public int cbSize; public Guid InterfaceClassGuid; public int Flags; public IntPtr Reserved; }

    [DllImport("setupapi.dll", SetLastError = true)]
    static extern IntPtr SetupDiGetClassDevs(ref Guid classGuid, IntPtr enumerator, IntPtr parent, int flags);
    [DllImport("setupapi.dll", SetLastError = true)]
    static extern bool SetupDiEnumDeviceInterfaces(IntPtr set, IntPtr info, ref Guid guid, int index, ref SP_DEVICE_INTERFACE_DATA data);
    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool SetupDiGetDeviceInterfaceDetail(IntPtr set, ref SP_DEVICE_INTERFACE_DATA data, IntPtr detail, int size, out int required, IntPtr info);
    [DllImport("setupapi.dll")]
    static extern bool SetupDiDestroyDeviceInfoList(IntPtr set);
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern SafeFileHandle CreateFile(string name, uint access, uint share, IntPtr security, uint disposition, uint flags, IntPtr template);

    [StructLayout(LayoutKind.Sequential, Pack = 1)]
    struct USB_INTERFACE_DESCRIPTOR { public byte bLength, bDescriptorType, bInterfaceNumber, bAlternateSetting, bNumEndpoints, bInterfaceClass, bInterfaceSubClass, bInterfaceProtocol, iInterface; }
    [StructLayout(LayoutKind.Sequential)]
    public struct WINUSB_PIPE_INFORMATION { public int PipeType; public byte PipeId; public ushort MaximumPacketSize; public byte Interval; }
    [StructLayout(LayoutKind.Sequential, Pack = 1)]
    struct WINUSB_SETUP_PACKET { public byte RequestType, Request; public ushort Value, Index, Length; }

    [DllImport("winusb.dll", SetLastError = true)] static extern bool WinUsb_Initialize(SafeFileHandle device, out IntPtr handle);
    [DllImport("winusb.dll", SetLastError = true)] static extern bool WinUsb_Free(IntPtr handle);
    [DllImport("winusb.dll", SetLastError = true)] static extern bool WinUsb_QueryInterfaceSettings(IntPtr handle, byte alternate, out USB_INTERFACE_DESCRIPTOR descriptor);
    [DllImport("winusb.dll", SetLastError = true)] static extern bool WinUsb_QueryPipe(IntPtr handle, byte alternate, byte index, out WINUSB_PIPE_INFORMATION pipe);
    [DllImport("winusb.dll", SetLastError = true)] static extern bool WinUsb_ControlTransfer(IntPtr handle, WINUSB_SETUP_PACKET setup, byte[] buffer, uint length, out uint transferred, IntPtr overlapped);
    [DllImport("winusb.dll", SetLastError = true)] static extern bool WinUsb_WritePipe(IntPtr handle, byte pipe, byte[] buffer, uint length, out uint written, IntPtr overlapped);
    [DllImport("winusb.dll", SetLastError = true)] static extern bool WinUsb_ReadPipe(IntPtr handle, byte pipe, byte[] buffer, uint length, out uint read, IntPtr overlapped);
    [DllImport("winusb.dll", SetLastError = true)] static extern bool WinUsb_SetPipePolicy(IntPtr handle, byte pipe, uint policy, uint length, ref uint value);

    const int DIGCF_PRESENT = 0x2, DIGCF_DEVICEINTERFACE = 0x10;
    const uint PIPE_TRANSFER_TIMEOUT = 0x03;

    // The device interfaces of `guid` present now, by their paths.
    public static List<string> Paths(Guid guid) {
        List<string> paths = new List<string>();
        IntPtr set = SetupDiGetClassDevs(ref guid, IntPtr.Zero, IntPtr.Zero, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
        if (set == new IntPtr(-1)) return paths;
        try {
            for (int i = 0; ; i++) {
                SP_DEVICE_INTERFACE_DATA data = new SP_DEVICE_INTERFACE_DATA();
                data.cbSize = Marshal.SizeOf(data);
                if (!SetupDiEnumDeviceInterfaces(set, IntPtr.Zero, ref guid, i, ref data)) break;
                int required;
                SetupDiGetDeviceInterfaceDetail(set, ref data, IntPtr.Zero, 0, out required, IntPtr.Zero);
                IntPtr detail = Marshal.AllocHGlobal(required);
                try {
                    // SP_DEVICE_INTERFACE_DETAIL_DATA_W: its cbSize is the fixed part, 8 bytes on
                    // 64-bit Windows (a DWORD and a WCHAR, padded), 6 on 32-bit.
                    Marshal.WriteInt32(detail, IntPtr.Size == 8 ? 8 : 6);
                    if (SetupDiGetDeviceInterfaceDetail(set, ref data, detail, required, out required, IntPtr.Zero))
                        paths.Add(Marshal.PtrToStringUni(IntPtr.Add(detail, 4)));
                } finally { Marshal.FreeHGlobal(detail); }
            }
        } finally { SetupDiDestroyDeviceInfoList(set); }
        return paths;
    }

    public static byte[] Payload(int index, int length) {
        byte[] b = new byte[length];
        for (int i = 0; i < length; i++) b[i] = (byte)((i * 7 + index * 13 + 1) & 0xFF);
        return b;
    }

    public static string Sha(byte[] data, int length) {
        using (SHA256 h = SHA256.Create()) {
            return BitConverter.ToString(h.ComputeHash(data, 0, length)).Replace("-", "").ToLowerInvariant();
        }
    }

    static string Fail(string what) { return "error|" + what + ": Win32 error " + Marshal.GetLastWin32Error(); }

    // Every line of the device's answers, through WinUSB on the device interface at `path`.
    public static List<string> Run(string path, int[] echoLengths, int patternValue, int patternLength, int keepLength, int counts) {
        List<string> said = new List<string>();
        // WinUSB takes only a handle opened for overlapped I/O, even for the synchronous calls.
        SafeFileHandle file = CreateFile(path, 0xC0000000, 3, IntPtr.Zero, 3, 0x40000080, IntPtr.Zero);
        if (file.IsInvalid) { said.Add(Fail("CreateFile")); return said; }
        IntPtr usb;
        if (!WinUsb_Initialize(file, out usb)) { said.Add(Fail("WinUsb_Initialize")); file.Dispose(); return said; }
        try {
            USB_INTERFACE_DESCRIPTOR iface;
            if (!WinUsb_QueryInterfaceSettings(usb, 0, out iface)) { said.Add(Fail("WinUsb_QueryInterfaceSettings")); return said; }
            byte bulkOut = 0, bulkIn = 0, interruptIn = 0;
            for (byte i = 0; i < iface.bNumEndpoints; i++) {
                WINUSB_PIPE_INFORMATION pipe;
                if (!WinUsb_QueryPipe(usb, 0, i, out pipe)) { said.Add(Fail("WinUsb_QueryPipe")); return said; }
                said.Add(string.Format("pipe|0x{0:x2}|{1}|{2}", pipe.PipeId, pipe.PipeType, pipe.MaximumPacketSize));
                bool input = (pipe.PipeId & 0x80) != 0;
                if (pipe.PipeType == 2 && !input) bulkOut = pipe.PipeId;
                if (pipe.PipeType == 2 && input) bulkIn = pipe.PipeId;
                if (pipe.PipeType == 3 && input) interruptIn = pipe.PipeId;
                uint timeout = 5000;
                WinUsb_SetPipePolicy(usb, pipe.PipeId, PIPE_TRANSFER_TIMEOUT, 4, ref timeout);
            }
            if (bulkOut == 0 || bulkIn == 0 || interruptIn == 0) { said.Add("error|the interface has no bulk OUT, bulk IN and interrupt IN"); return said; }
            uint n;
            // An answer another program left unread would be taken for this one's: read it away.
            uint drain = 300;
            WinUsb_SetPipePolicy(usb, bulkIn, PIPE_TRANSFER_TIMEOUT, 4, ref drain);
            byte[] scrap = new byte[512];
            while (WinUsb_ReadPipe(usb, bulkIn, scrap, (uint)scrap.Length, out n, IntPtr.Zero) && n > 0) { }
            uint timeout5 = 5000;
            WinUsb_SetPipePolicy(usb, bulkIn, PIPE_TRANSFER_TIMEOUT, 4, ref timeout5);

            WINUSB_SETUP_PACKET setup = new WINUSB_SETUP_PACKET();
            setup.RequestType = 0xC1; setup.Request = 0x01; setup.Value = (ushort)patternValue; setup.Index = 0; setup.Length = (ushort)patternLength;
            byte[] answer = new byte[patternLength];
            if (WinUsb_ControlTransfer(usb, setup, answer, (uint)answer.Length, out n, IntPtr.Zero)) said.Add("pattern|" + n + "|" + Sha(answer, (int)n));
            else said.Add(Fail("request 0x01"));

            byte[] kept = Payload(100, keepLength);
            setup.RequestType = 0x41; setup.Request = 0x02; setup.Value = 0; setup.Length = (ushort)keepLength;
            if (!WinUsb_ControlTransfer(usb, setup, kept, (uint)kept.Length, out n, IntPtr.Zero)) said.Add(Fail("request 0x02"));
            setup.RequestType = 0xC1; setup.Request = 0x03;
            answer = new byte[keepLength];
            if (WinUsb_ControlTransfer(usb, setup, answer, (uint)answer.Length, out n, IntPtr.Zero)) said.Add("kept|" + n + "|" + Sha(answer, (int)n));
            else said.Add(Fail("request 0x03"));

            for (int k = 0; k < echoLengths.Length; k++) {
                byte[] sent = Payload(k, echoLengths[k]);
                if (!WinUsb_WritePipe(usb, bulkOut, sent, (uint)sent.Length, out n, IntPtr.Zero)) { said.Add(Fail("bulk OUT of " + sent.Length)); continue; }
                byte[] back = new byte[sent.Length];
                int got = 0;
                while (got < back.Length) {
                    byte[] piece = new byte[back.Length - got];
                    if (!WinUsb_ReadPipe(usb, bulkIn, piece, (uint)piece.Length, out n, IntPtr.Zero) || n == 0) break;
                    Array.Copy(piece, 0, back, got, (int)n);
                    got += (int)n;
                }
                said.Add("echo|" + got + "|" + Sha(back, got));
            }

            List<string> values = new List<string>();
            byte[] count = new byte[8];
            for (int k = 0; k < counts; k++) {
                if (!WinUsb_ReadPipe(usb, interruptIn, count, (uint)count.Length, out n, IntPtr.Zero) || n < 4) { said.Add(Fail("interrupt IN")); break; }
                values.Add(BitConverter.ToUInt32(count, 0).ToString());
            }
            said.Add("counter|" + string.Join(",", values.ToArray()));
        } finally {
            WinUsb_Free(usb);
            file.Dispose();
        }
        return said;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct SP_DEVINFO_DATA { public int cbSize; public Guid ClassGuid; public int DevInst; public IntPtr Reserved; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct SP_DEVINSTALL_PARAMS {
        public int cbSize; public int Flags; public int FlagsEx; public IntPtr hwndParent; public IntPtr InstallMsgHandler;
        public IntPtr InstallMsgHandlerContext; public IntPtr FileQueue; public UIntPtr ClassInstallReserved; public int Reserved;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string DriverPath;
    }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct SP_DRVINFO_DATA {
        public int cbSize; public int DriverType; public UIntPtr Reserved;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string Description;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string MfgName;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string ProviderName;
        public long DriverDate; public long DriverVersion;
    }
    [DllImport("setupapi.dll", SetLastError = true)] static extern IntPtr SetupDiCreateDeviceInfoList(IntPtr classGuid, IntPtr parent);
    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern bool SetupDiOpenDeviceInfo(IntPtr set, string instanceId, IntPtr parent, int flags, ref SP_DEVINFO_DATA data);
    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern bool SetupDiGetDeviceInstallParams(IntPtr set, ref SP_DEVINFO_DATA data, ref SP_DEVINSTALL_PARAMS p);
    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern bool SetupDiSetDeviceInstallParams(IntPtr set, ref SP_DEVINFO_DATA data, ref SP_DEVINSTALL_PARAMS p);
    [DllImport("setupapi.dll", SetLastError = true)] static extern bool SetupDiBuildDriverInfoList(IntPtr set, ref SP_DEVINFO_DATA data, int type);
    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern bool SetupDiEnumDriverInfo(IntPtr set, ref SP_DEVINFO_DATA data, int type, int index, ref SP_DRVINFO_DATA info);
    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern bool SetupDiSetSelectedDriver(IntPtr set, ref SP_DEVINFO_DATA data, ref SP_DRVINFO_DATA info);
    [DllImport("newdev.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern bool DiInstallDevice(IntPtr hwnd, IntPtr set, ref SP_DEVINFO_DATA data, ref SP_DRVINFO_DATA info, int flags, out bool reboot);

    // winusb.inf's "WinUsb Device" installed on the device, chosen from the class's drivers in that
    // one INF (DI_ENUMSINGLEINF, the excluded drivers allowed: DI_FLAGSEX_ALLOWEXCLUDEDDRVS) since
    // no ID of the device matches it. Needs an administrator, or SYSTEM.
    public static string InstallWinUsb(string instanceId) {
        IntPtr set = SetupDiCreateDeviceInfoList(IntPtr.Zero, IntPtr.Zero);
        try {
            SP_DEVINFO_DATA data = new SP_DEVINFO_DATA(); data.cbSize = Marshal.SizeOf(data);
            if (!SetupDiOpenDeviceInfo(set, instanceId, IntPtr.Zero, 0, ref data)) return Fail("SetupDiOpenDeviceInfo");
            SP_DEVINSTALL_PARAMS p = new SP_DEVINSTALL_PARAMS(); p.cbSize = Marshal.SizeOf(p);
            if (!SetupDiGetDeviceInstallParams(set, ref data, ref p)) return Fail("SetupDiGetDeviceInstallParams");
            p.Flags |= 0x00010000; p.FlagsEx |= 0x00000800;
            p.DriverPath = Environment.GetFolderPath(Environment.SpecialFolder.Windows) + "\\INF\\winusb.inf";
            if (!SetupDiSetDeviceInstallParams(set, ref data, ref p)) return Fail("SetupDiSetDeviceInstallParams");
            if (!SetupDiBuildDriverInfoList(set, ref data, 1)) return Fail("SetupDiBuildDriverInfoList");
            for (int i = 0; ; i++) {
                SP_DRVINFO_DATA info = new SP_DRVINFO_DATA(); info.cbSize = Marshal.SizeOf(info);
                if (!SetupDiEnumDriverInfo(set, ref data, 1, i, ref info)) break;
                if (!info.Description.Contains("WinUsb")) continue;
                bool reboot;
                if (!SetupDiSetSelectedDriver(set, ref data, ref info)) return Fail("SetupDiSetSelectedDriver");
                if (!DiInstallDevice(IntPtr.Zero, set, ref data, ref info, 0, out reboot)) return Fail("DiInstallDevice");
                return "installed|" + info.Description + (reboot ? ", a restart needed" : "");
            }
            return "error|winusb.inf offers no WinUsb Device";
        } finally { SetupDiDestroyDeviceInfoList(set); }
    }
}
'@

# The device's own interface GUID, which WinUSB registers where the device's extended property
# reached the registry, and the interface every USB device has (GUID_DEVINTERFACE_USB_DEVICE),
# which the Remote Desktop USB hub registers for a redirected device and through which a handle
# reaches WinUSB as well (libusb's way on Windows): the hub reads no Microsoft OS descriptor, so a
# redirected device has the property only where a driver package wrote it.
$guid = [Guid]'238a1e71-8400-4ee9-a97e-b6db8ecc2435'
$usbDevice = [Guid]'a5dcbf10-6530-11d2-901f-00c04fb951ed'
function DevicePaths {
    $mine = [RemoUsbGuest]::Paths($guid)
    if ($mine.Count -gt 0) { return @($mine) }
    $service = $null
    foreach ($d in @(Get-PnpDevice -PresentOnly -ErrorAction SilentlyContinue | Where-Object { $_.InstanceId -like 'USB\VID_1209&PID_0001*' })) {
        $service = (Get-PnpDeviceProperty -InstanceId $d.InstanceId -KeyName DEVPKEY_Device_Service -ErrorAction SilentlyContinue).Data
    }
    if ($service -ne 'WINUSB') { return @() }
    return @([RemoUsbGuest]::Paths($usbDevice) | Where-Object { $_ -like '*vid_1209&pid_0001*' })
}
try {
    # The device comes a moment after the page shares it, and its driver after it: wait here.
    $until = (Get-Date).AddSeconds($WaitSeconds)
    do {
        $devices = @(Get-PnpDevice -PresentOnly -ErrorAction SilentlyContinue | Where-Object { $_.InstanceId -like 'USB\VID_1209&PID_0001*' })
        $paths = @(DevicePaths)
        if ($paths.Count -gt 0) { break }
        Start-Sleep -Milliseconds 500
    } while ((Get-Date) -lt $until)
    foreach ($d in $devices) {
        $p = @{}
        foreach ($key in 'DEVPKEY_Device_Service', 'DEVPKEY_Device_DriverInfPath', 'DEVPKEY_Device_Parent', 'DEVPKEY_Device_HardwareIds', 'DEVPKEY_Device_CompatibleIds') {
            $p[$key] = (Get-PnpDeviceProperty -InstanceId $d.InstanceId -KeyName $key -ErrorAction SilentlyContinue).Data
        }
        Say ("device|{0}|{1}|{2}|{3}|{4}|{5}" -f $d.InstanceId, $d.Status, $d.Class, $p['DEVPKEY_Device_Service'], $p['DEVPKEY_Device_DriverInfPath'], $p['DEVPKEY_Device_Parent'])
        Say ("ids|{0}|{1}" -f (@($p['DEVPKEY_Device_HardwareIds']) -join ';'), (@($p['DEVPKEY_Device_CompatibleIds']) -join ';'))
    }
    if ($devices.Count -eq 0) { Say 'error|no device 1209:0001 present' }
    if ($paths.Count -eq 0 -and $devices.Count -gt 0 -and $InstallWinUsb) {
        Say ([RemoUsbGuest]::InstallWinUsb($devices[0].InstanceId))
        $until = (Get-Date).AddSeconds(15)
        do { Start-Sleep -Milliseconds 500; $paths = @(DevicePaths) } while ($paths.Count -eq 0 -and (Get-Date) -lt $until)
    }
    if ($paths.Count -eq 0) {
        Say "error|no device interface of the device to open: WinUSB is not its driver, or it is not this session's"
    } else {
        Say "opened|$($paths[0])"
        foreach ($line in [RemoUsbGuest]::Run($paths[0], [int[]](1, 100, 512, 1000, 4000), 0x1234, 64, 40, 3)) { Say $line }
    }
} catch {
    Say ("error|" + ($_.Exception.Message -replace '[\r\n|]+', ' '))
}
if ($Out) { [IO.File]::WriteAllLines($Out, $lines) } else { $lines | ForEach-Object { $_ } }
