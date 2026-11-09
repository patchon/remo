//! The server's reason for ending a session: the `errorInfo` of a Set Error
//! Info PDU (MS-RDPBCGR 2.2.5.1.1), which a server sends just before it
//! disconnects, and whose codes and meanings the specification lists in four
//! tables (protocol-independent, licensing, Connection Broker, RDP-specific).
//! The session keeps the last one it read and hands it on in
//! [`RdpError::Disconnected`](crate::RdpError::Disconnected), so a frontend
//! can say why the server ended the session rather than "connection closed"
//! (COR-006, D-11 in `docs/audit/2026-10-30-full-review/`).

use std::fmt;

/// An `errorInfo` code (MS-RDPBCGR 2.2.5.1.1). `Display` writes the
/// specification's meaning and name for a code it lists, and the bare code
/// for one it does not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ErrorInfo(pub u32);

impl ErrorInfo {
    /// ERRINFO_NONE: no error, which the specification says to ignore.
    pub const NONE: Self = Self(0);

    /// The specification's name for the code (`ERRINFO_...`), if it lists it.
    #[must_use]
    pub fn name(self) -> Option<&'static str> {
        described(self.0).map(|(name, _)| name)
    }

    /// The specification's meaning for the code, one line, if it lists it.
    #[must_use]
    pub fn meaning(self) -> Option<&'static str> {
        described(self.0).map(|(_, meaning)| meaning)
    }
}

impl fmt::Display for ErrorInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match described(self.0) {
            Some((name, meaning)) => write!(f, "{meaning} ({name}, 0x{:08x})", self.0),
            None => write!(f, "errorInfo 0x{:08x}", self.0),
        }
    }
}

/// MS-RDPBCGR 2.2.5.1.1's four tables, each code's name and its meaning in
/// one line, in the specification's order and words.
#[allow(clippy::too_many_lines)] // the specification's table, one arm a row
fn described(code: u32) -> Option<(&'static str, &'static str)> {
    Some(match code {
        // Protocol-independent codes.
        0x0000_0000 => ("ERRINFO_NONE", "no error has occurred"),
        0x0000_0001 => ("ERRINFO_RPC_INITIATED_DISCONNECT", "the disconnection was initiated by an administrative tool on the server in another session"),
        0x0000_0002 => ("ERRINFO_RPC_INITIATED_LOGOFF", "the disconnection was due to a forced logoff initiated by an administrative tool on the server in another session"),
        0x0000_0003 => ("ERRINFO_IDLE_TIMEOUT", "the idle session limit timer on the server has elapsed"),
        0x0000_0004 => ("ERRINFO_LOGON_TIMEOUT", "the active session limit timer on the server has elapsed"),
        0x0000_0005 => ("ERRINFO_DISCONNECTED_BY_OTHERCONNECTION", "another user connected to the server, forcing the disconnection of the current connection"),
        0x0000_0006 => ("ERRINFO_OUT_OF_MEMORY", "the server ran out of available memory resources"),
        0x0000_0007 => ("ERRINFO_SERVER_DENIED_CONNECTION", "the server denied the connection"),
        0x0000_0009 => ("ERRINFO_SERVER_INSUFFICIENT_PRIVILEGES", "the user cannot connect to the server due to insufficient access privileges"),
        0x0000_000A => ("ERRINFO_SERVER_FRESH_CREDENTIALS_REQUIRED", "the server does not accept saved user credentials and requires that the user enter their credentials for each connection"),
        0x0000_000B => ("ERRINFO_RPC_INITIATED_DISCONNECT_BYUSER", "the disconnection was initiated by an administrative tool on the server running in the user's session"),
        0x0000_000C => ("ERRINFO_LOGOFF_BY_USER", "the disconnection was initiated by the user logging off his or her session on the server"),
        0x0000_000F => ("ERRINFO_CLOSE_STACK_ON_DRIVER_NOT_READY", "the display driver in the remote session did not report any status within the time allotted for startup"),
        0x0000_0010 => ("ERRINFO_SERVER_DWM_CRASH", "the DWM process running in the remote session terminated unexpectedly"),
        0x0000_0011 => ("ERRINFO_CLOSE_STACK_ON_DRIVER_FAILURE", "the display driver in the remote session was unable to complete all the tasks required for startup"),
        0x0000_0012 => ("ERRINFO_CLOSE_STACK_ON_DRIVER_IFACE_FAILURE", "the display driver in the remote session started up successfully, but due to internal failures was not usable by the remoting stack"),
        0x0000_0017 => ("ERRINFO_SERVER_WINLOGON_CRASH", "the Winlogon process running in the remote session terminated unexpectedly"),
        0x0000_0018 => ("ERRINFO_SERVER_CSRSS_CRASH", "the CSRSS process running in the remote session terminated unexpectedly"),
        0x0000_0019 => ("ERRINFO_SERVER_SHUTDOWN", "the remote server is busy shutting down"),
        0x0000_001A => ("ERRINFO_SERVER_REBOOT", "the remote server is busy rebooting"),
        // Protocol-independent licensing codes.
        0x0000_0100 => ("ERRINFO_LICENSE_INTERNAL", "an internal error has occurred in the Terminal Services licensing component"),
        0x0000_0101 => ("ERRINFO_LICENSE_NO_LICENSE_SERVER", "a Remote Desktop License Server could not be found to provide a license"),
        0x0000_0102 => ("ERRINFO_LICENSE_NO_LICENSE", "there are no Client Access Licenses available for the target remote computer"),
        0x0000_0103 => ("ERRINFO_LICENSE_BAD_CLIENT_MSG", "the remote computer received an invalid licensing message from the client"),
        0x0000_0104 => ("ERRINFO_LICENSE_HWID_DOESNT_MATCH_LICENSE", "the Client Access License stored by the client has been modified"),
        0x0000_0105 => ("ERRINFO_LICENSE_BAD_CLIENT_LICENSE", "the Client Access License stored by the client is in an invalid format"),
        0x0000_0106 => ("ERRINFO_LICENSE_CANT_FINISH_PROTOCOL", "network problems have caused the licensing protocol to be terminated"),
        0x0000_0107 => ("ERRINFO_LICENSE_CLIENT_ENDED_PROTOCOL", "the client prematurely ended the licensing protocol"),
        0x0000_0108 => ("ERRINFO_LICENSE_BAD_CLIENT_ENCRYPTION", "a licensing message was incorrectly encrypted"),
        0x0000_0109 => ("ERRINFO_LICENSE_CANT_UPGRADE_LICENSE", "the Client Access License stored by the client could not be upgraded or renewed"),
        0x0000_010A => ("ERRINFO_LICENSE_NO_REMOTE_CONNECTIONS", "the remote computer is not licensed to accept remote connections"),
        // Protocol-independent codes generated by Connection Broker.
        0x0000_0400 => ("ERRINFO_CB_DESTINATION_NOT_FOUND", "the target endpoint could not be found"),
        0x0000_0402 => ("ERRINFO_CB_LOADING_DESTINATION", "the target endpoint to which the client is being redirected is disconnecting from the Connection Broker"),
        0x0000_0404 => ("ERRINFO_CB_REDIRECTING_TO_DESTINATION", "an error occurred while the connection was being redirected to the target endpoint"),
        0x0000_0405 => ("ERRINFO_CB_SESSION_ONLINE_VM_WAKE", "an error occurred while the target endpoint (a virtual machine) was being awakened"),
        0x0000_0406 => ("ERRINFO_CB_SESSION_ONLINE_VM_BOOT", "an error occurred while the target endpoint (a virtual machine) was being started"),
        0x0000_0407 => ("ERRINFO_CB_SESSION_ONLINE_VM_NO_DNS", "the IP address of the target endpoint (a virtual machine) cannot be determined"),
        0x0000_0408 => ("ERRINFO_CB_DESTINATION_POOL_NOT_FREE", "there are no available endpoints in the pool managed by the Connection Broker"),
        0x0000_0409 => ("ERRINFO_CB_CONNECTION_CANCELLED", "processing of the connection has been canceled"),
        0x0000_0410 => ("ERRINFO_CB_CONNECTION_ERROR_INVALID_SETTINGS", "the settings contained in the routingToken field of the X.224 Connection Request PDU cannot be validated"),
        0x0000_0411 => ("ERRINFO_CB_SESSION_ONLINE_VM_BOOT_TIMEOUT", "a time-out occurred while the target endpoint (a virtual machine) was being started"),
        0x0000_0412 => ("ERRINFO_CB_SESSION_ONLINE_VM_SESSMON_FAILED", "a session monitoring error occurred while the target endpoint (a virtual machine) was being started"),
        // RDP specific codes.
        0x0000_10C9 => ("ERRINFO_UNKNOWNPDUTYPE2", "unknown pduType2 field in a received Share Data Header"),
        0x0000_10CA => ("ERRINFO_UNKNOWNPDUTYPE", "unknown pduType field in a received Share Control Header"),
        0x0000_10CB => ("ERRINFO_DATAPDUSEQUENCE", "an out-of-sequence Slow-Path Data PDU has been received"),
        0x0000_10CD => ("ERRINFO_CONTROLPDUSEQUENCE", "an out-of-sequence Demand Active, Confirm Active, Deactivate All or Enhanced Security Server Redirection PDU has been received"),
        0x0000_10CE => ("ERRINFO_INVALIDCONTROLPDUACTION", "a Control PDU has been received with an invalid action field"),
        0x0000_10CF => ("ERRINFO_INVALIDINPUTPDUTYPE", "an input event has been received with an invalid messageType or eventCode field"),
        0x0000_10D0 => ("ERRINFO_INVALIDINPUTPDUMOUSE", "a mouse event has been received with an invalid pointerFlags field"),
        0x0000_10D1 => ("ERRINFO_INVALIDREFRESHRECTPDU", "an invalid Refresh Rect PDU has been received"),
        0x0000_10D2 => ("ERRINFO_CREATEUSERDATAFAILED", "the server failed to construct the GCC Conference Create Response user data"),
        0x0000_10D3 => ("ERRINFO_CONNECTFAILED", "processing during the Channel Connection phase of the RDP Connection Sequence has failed"),
        0x0000_10D4 => ("ERRINFO_CONFIRMACTIVEWRONGSHAREID", "a Confirm Active PDU was received from the client with an invalid shareID field"),
        0x0000_10D5 => ("ERRINFO_CONFIRMACTIVEWRONGORIGINATOR", "a Confirm Active PDU was received from the client with an invalid originatorID field"),
        0x0000_10DA => ("ERRINFO_PERSISTENTKEYPDUBADLENGTH", "there is not enough data to process a Persistent Key List PDU"),
        0x0000_10DB => ("ERRINFO_PERSISTENTKEYPDUILLEGALFIRST", "a Persistent Key List PDU marked as PERSIST_PDU_FIRST was received after a prior one also marked so"),
        0x0000_10DC => ("ERRINFO_PERSISTENTKEYPDUTOOMANYTOTALKEYS", "a Persistent Key List PDU specified a total number of bitmap cache entries larger than 262144"),
        0x0000_10DD => ("ERRINFO_PERSISTENTKEYPDUTOOMANYCACHEKEYS", "a Persistent Key List PDU specified an invalid total number of keys for a bitmap cache"),
        0x0000_10DE => ("ERRINFO_INPUTPDUBADLENGTH", "there is not enough data to process Input Event PDU Data or a Fast-Path Input Event PDU"),
        0x0000_10DF => ("ERRINFO_BITMAPCACHEERRORPDUBADLENGTH", "there is not enough data to process the header fields of the Bitmap Cache Error PDU Data"),
        0x0000_10E0 => ("ERRINFO_SECURITYDATATOOSHORT", "the dataSignature, or the fipsInformation and dataSignature, of a Fast-Path Input Event PDU do not contain enough data"),
        0x0000_10E1 => ("ERRINFO_VCHANNELDATATOOSHORT", "there is not enough data to read the virtual channel configuration data or a complete Channel PDU Header"),
        0x0000_10E2 => ("ERRINFO_SHAREDATATOOSHORT", "there is not enough data to process Control PDU Data, a Share Control or Share Data Header, or Font List PDU Data"),
        0x0000_10E3 => ("ERRINFO_BADSUPRESSOUTPUTPDU", "there is not enough data to process Suppress Output PDU Data, or its allowDisplayUpdates field is invalid"),
        0x0000_10E5 => ("ERRINFO_CONFIRMACTIVEPDUTOOSHORT", "there is not enough data to read the fields of the Confirm Active PDU Data"),
        0x0000_10E7 => ("ERRINFO_CAPABILITYSETTOOSMALL", "there is not enough data to read the capabilitySetType and lengthCapability fields of a received Capability Set"),
        0x0000_10E8 => ("ERRINFO_CAPABILITYSETTOOLARGE", "a Capability Set has been received with a lengthCapability greater than the total length of the data received"),
        0x0000_10E9 => ("ERRINFO_NOCURSORCACHE", "the Pointer Capability Set gives no cursor cache: colorPointerCacheSize is zero and pointerCacheSize is zero or absent"),
        0x0000_10EA => ("ERRINFO_BADCAPABILITIES", "the capabilities received from the client in the Confirm Active PDU were not accepted by the server"),
        0x0000_10EC => ("ERRINFO_VIRTUALCHANNELDECOMPRESSIONERR", "an error occurred while using the bulk compressor to decompress a Virtual Channel PDU"),
        0x0000_10ED => ("ERRINFO_INVALIDVCCOMPRESSIONTYPE", "an invalid bulk compression package was specified in the flags field of the Channel PDU Header"),
        0x0000_10EF => ("ERRINFO_INVALIDCHANNELID", "an invalid MCS channel ID was specified in the mcsPdu field of the Virtual Channel PDU"),
        0x0000_10F0 => ("ERRINFO_VCHANNELSTOOMANY", "the client requested more than the maximum allowed 31 static virtual channels in the Client Network Data"),
        0x0000_10F3 => ("ERRINFO_REMOTEAPPSNOTENABLED", "the INFO_RAIL flag must be set in the Info Packet, as the session on the remote server can only host remote applications"),
        0x0000_10F4 => ("ERRINFO_CACHECAPNOTSET", "the client sent a Persistent Key List PDU without the prerequisite Revision 2 Bitmap Cache Capability Set in the Confirm Active PDU"),
        0x0000_10F5 => ("ERRINFO_BITMAPCACHEERRORPDUBADLENGTH2", "the NumInfoBlocks field in the Bitmap Cache Error PDU Data is inconsistent with the amount of data in the Info field"),
        0x0000_10F6 => ("ERRINFO_OFFSCRCACHEERRORPDUBADLENGTH", "there is not enough data to process an Offscreen Bitmap Cache Error PDU"),
        0x0000_10F7 => ("ERRINFO_DNGCACHEERRORPDUBADLENGTH", "there is not enough data to process a DrawNineGrid Cache Error PDU"),
        0x0000_10F8 => ("ERRINFO_GDIPLUSPDUBADLENGTH", "there is not enough data to process a GDI+ Error PDU"),
        0x0000_1111 => ("ERRINFO_SECURITYDATATOOSHORT2", "there is not enough data to read a Basic Security Header"),
        0x0000_1112 => ("ERRINFO_SECURITYDATATOOSHORT3", "there is not enough data to read a Non-FIPS Security Header or FIPS Security Header"),
        0x0000_1113 => ("ERRINFO_SECURITYDATATOOSHORT4", "there is not enough data to read the basicSecurityHeader and length fields of the Security Exchange PDU Data"),
        0x0000_1114 => ("ERRINFO_SECURITYDATATOOSHORT5", "there is not enough data to read the fields of the Info Packet up to and including WorkingDir"),
        0x0000_1115 => ("ERRINFO_SECURITYDATATOOSHORT6", "there is not enough data to read the fields of the Info Packet up to and including cbWorkingDir"),
        0x0000_1116 => ("ERRINFO_SECURITYDATATOOSHORT7", "there is not enough data to read the clientAddressFamily and cbClientAddress fields in the Extended Info Packet"),
        0x0000_1117 => ("ERRINFO_SECURITYDATATOOSHORT8", "there is not enough data to read the clientAddress field in the Extended Info Packet"),
        0x0000_1118 => ("ERRINFO_SECURITYDATATOOSHORT9", "there is not enough data to read the cbClientDir field in the Extended Info Packet"),
        0x0000_1119 => ("ERRINFO_SECURITYDATATOOSHORT10", "there is not enough data to read the clientDir field in the Extended Info Packet"),
        0x0000_111A => ("ERRINFO_SECURITYDATATOOSHORT11", "there is not enough data to read the clientTimeZone field in the Extended Info Packet"),
        0x0000_111B => ("ERRINFO_SECURITYDATATOOSHORT12", "there is not enough data to read the clientSessionId field in the Extended Info Packet"),
        0x0000_111C => ("ERRINFO_SECURITYDATATOOSHORT13", "there is not enough data to read the performanceFlags field in the Extended Info Packet"),
        0x0000_111D => ("ERRINFO_SECURITYDATATOOSHORT14", "there is not enough data to read the cbAutoReconnectCookie field in the Extended Info Packet"),
        0x0000_111E => ("ERRINFO_SECURITYDATATOOSHORT15", "there is not enough data to read the autoReconnectCookie field in the Extended Info Packet"),
        0x0000_111F => ("ERRINFO_SECURITYDATATOOSHORT16", "the cbAutoReconnectCookie field in the Extended Info Packet contains a value larger than the maximum allowed length of 128 bytes"),
        0x0000_1120 => ("ERRINFO_SECURITYDATATOOSHORT17", "there is not enough data to read the clientAddressFamily and cbClientAddress fields in the Extended Info Packet"),
        0x0000_1121 => ("ERRINFO_SECURITYDATATOOSHORT18", "there is not enough data to read the clientAddress field in the Extended Info Packet"),
        0x0000_1122 => ("ERRINFO_SECURITYDATATOOSHORT19", "there is not enough data to read the cbClientDir field in the Extended Info Packet"),
        0x0000_1123 => ("ERRINFO_SECURITYDATATOOSHORT20", "there is not enough data to read the clientDir field in the Extended Info Packet"),
        0x0000_1124 => ("ERRINFO_SECURITYDATATOOSHORT21", "there is not enough data to read the clientTimeZone field in the Extended Info Packet"),
        0x0000_1125 => ("ERRINFO_SECURITYDATATOOSHORT22", "there is not enough data to read the clientSessionId field in the Extended Info Packet"),
        0x0000_1126 => ("ERRINFO_SECURITYDATATOOSHORT23", "there is not enough data to read the Client Info PDU Data"),
        0x0000_1129 => ("ERRINFO_BADMONITORDATA", "the Client Monitor Data holds fewer TS_MONITOR_DEF structures than its monitorCount says"),
        0x0000_112A => ("ERRINFO_VCDECOMPRESSEDREASSEMBLEFAILED", "the server-side decompression buffer is invalid, or the decompressed VC data exceeds the chunking size of the Virtual Channel Capability Set"),
        0x0000_112B => ("ERRINFO_VCDATATOOLONG", "the size of a received Virtual Channel PDU exceeds the chunking size specified in the Virtual Channel Capability Set"),
        0x0000_112C => ("ERRINFO_BAD_FRAME_ACK_DATA", "there is not enough data to read a TS_FRAME_ACKNOWLEDGE_PDU"),
        0x0000_112D => ("ERRINFO_GRAPHICSMODENOTSUPPORTED", "the graphics mode requested by the client is not supported by the server"),
        0x0000_112E => ("ERRINFO_GRAPHICSSUBSYSTEMRESETFAILED", "the server-side graphics subsystem failed to reset"),
        0x0000_112F => ("ERRINFO_GRAPHICSSUBSYSTEMFAILED", "the server-side graphics subsystem is in an error state and unable to continue graphics encoding"),
        0x0000_1130 => ("ERRINFO_TIMEZONEKEYNAMELENGTHTOOSHORT", "there is not enough data to read the cbDynamicDSTTimeZoneKeyName field in the Extended Info Packet"),
        0x0000_1131 => ("ERRINFO_TIMEZONEKEYNAMELENGTHTOOLONG", "the length reported in the cbDynamicDSTTimeZoneKeyName field of the Extended Info Packet is too long"),
        0x0000_1132 => ("ERRINFO_DYNAMICDSTDISABLEDFIELDMISSING", "the dynamicDaylightTimeDisabled field is not present in the Extended Info Packet"),
        0x0000_1133 => ("ERRINFO_VCDECODINGERROR", "an error occurred when processing dynamic virtual channel data"),
        0x0000_1134 => ("ERRINFO_VIRTUALDESKTOPTOOLARGE", "the width or height of the virtual desktop defined by the monitor layout in the Client Monitor Data is larger than the maximum allowed value of 32,766"),
        0x0000_1135 => ("ERRINFO_MONITORGEOMETRYVALIDATIONFAILED", "the monitor geometry defined by the Client Monitor Data is invalid"),
        0x0000_1136 => ("ERRINFO_INVALIDMONITORCOUNT", "the monitorCount field in the Client Monitor Data is too large"),
        0x0000_1191 => ("ERRINFO_UPDATESESSIONKEYFAILED", "an attempt to update the session keys while using Standard RDP Security mechanisms failed"),
        0x0000_1192 => ("ERRINFO_DECRYPTFAILED", "decryption, or session key creation, using Standard RDP Security mechanisms failed"),
        0x0000_1193 => ("ERRINFO_ENCRYPTFAILED", "encryption using Standard RDP Security mechanisms failed"),
        0x0000_1194 => ("ERRINFO_ENCPKGMISMATCH", "failed to find a usable Encryption Method in the encryptionMethods field of the Client Security Data"),
        0x0000_1195 => ("ERRINFO_DECRYPTFAILED2", "unencrypted data was encountered in a protocol stream which is meant to be encrypted with Standard RDP Security mechanisms"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The four tables, one code from each, read as the specification
    /// words them, and a code it does not list as the bare number.
    #[test]
    fn a_code_reads_as_the_specifications_meaning_and_name() {
        assert_eq!(
            ErrorInfo(0x0C).to_string(),
            "the disconnection was initiated by the user logging off his or her session on the server (ERRINFO_LOGOFF_BY_USER, 0x0000000c)"
        );
        assert_eq!(
            ErrorInfo(0x101).name(),
            Some("ERRINFO_LICENSE_NO_LICENSE_SERVER")
        );
        assert_eq!(
            ErrorInfo(0x409).name(),
            Some("ERRINFO_CB_CONNECTION_CANCELLED")
        );
        assert_eq!(
            ErrorInfo(0x10E8).meaning(),
            Some("a Capability Set has been received with a lengthCapability greater than the total length of the data received")
        );
        assert_eq!(ErrorInfo::NONE.name(), Some("ERRINFO_NONE"));
        assert_eq!(ErrorInfo(0x7777).to_string(), "errorInfo 0x00007777");
        assert_eq!(ErrorInfo(0x7777).name(), None);
    }

    /// Every entry is the specification's: the four tables hold 20, 11, 11
    /// and 78 rows, and no two share a name.
    #[test]
    fn the_table_is_the_specifications_four() {
        let listed: Vec<u32> = (0..=0x1200).filter(|&c| described(c).is_some()).collect();
        let count = |lo: u32, hi: u32| listed.iter().filter(|&&c| (lo..=hi).contains(&c)).count();
        assert_eq!(count(0x0000, 0x00FF), 20);
        assert_eq!(count(0x0100, 0x01FF), 11);
        assert_eq!(count(0x0400, 0x04FF), 11);
        assert_eq!(count(0x10C9, 0x1195), 78);
        assert_eq!(listed.len(), 20 + 11 + 11 + 78);
        let mut names: Vec<&str> = listed.iter().filter_map(|&c| ErrorInfo(c).name()).collect();
        let total = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), total, "a name is listed twice");
    }
}
