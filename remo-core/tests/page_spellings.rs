//! The card's Details explains a refused login, a login that took too long
//! and a changed protocol echo by core's own words (`explainFailure` in
//! `static/input.mjs`, docs/design/2026-10-19-connect-details.md): reworded
//! here, the page would say only the raw text, so the guard holds the two to
//! each other.

const PAGE: &str = include_str!("../../static/input.mjs");
const CSSP: &str = include_str!("../src/protocol/nla/cssp.rs");
const LOGIN: &str = include_str!("../src/client/login.rs");
const ERROR: &str = include_str!("../src/error.rs");
const ERROR_INFO: &str = include_str!("../src/protocol/pdu/error_info.rs");
const STORE: &str = include_str!("../../static/store.mjs");
const LICENSING: [&str; 4] = [
    include_str!("../src/protocol/lic/mod.rs"),
    include_str!("../src/protocol/lic/wire.rs"),
    include_str!("../src/protocol/lic/keys.rs"),
    include_str!("../src/protocol/lic/certificate.rs"),
];

#[test]
fn the_page_reads_a_refused_login_by_cores_words() {
    let words = "the server refused the login";
    assert!(
        CSSP.contains(&format!("\"{words}:")),
        "CredSSP's refusal begins {words:?}"
    );
    assert!(PAGE.contains(words), "explainFailure reads {words:?}");
}

#[test]
fn the_page_reads_a_login_past_its_deadline_by_cores_words() {
    let words = "login timed out";
    assert!(
        LOGIN.contains(&format!("RdpError::Io(format!(\"{words} after")),
        "the deadline's error begins {words:?}"
    );
    assert!(PAGE.contains(words), "explainFailure reads {words:?}");
}

#[test]
fn the_page_reads_a_refusal_before_the_credentials_by_cores_words() {
    let words = "before any user name or password was sent";
    assert!(
        CSSP.contains(words),
        "CredSSP's refusal of the NEGOTIATE says {words:?}"
    );
    assert!(PAGE.contains(words), "explainFailure reads {words:?}");
}

/// SC-8 of docs/audit/2026-11-16-server-compatibility.md: a server whose
/// CredSSP is below version 5 is refused before the AUTHENTICATE message,
/// and the card says what that means for the person by these words.
#[test]
fn the_page_reads_a_credssp_too_old_by_cores_words() {
    let words = "lack the CVE-2018-0886 binding hash";
    assert!(CSSP.contains(words), "the version's refusal says {words:?}");
    assert!(PAGE.contains(words), "explainFailure reads {words:?}");
}

/// COR-006 (D-11): a session the server ended with a Set Error Info PDU
/// before its disconnect is `RdpError::Disconnected`, whose text begins with
/// these words and carries the specification's meaning after them, which the
/// page reads out as the hint.
#[test]
fn the_page_reads_a_server_ended_session_by_cores_words() {
    let words = "the server ended the session";
    assert!(
        ERROR.contains(&format!("#[error(\"{words}: {{0}}\")]")),
        "Disconnected's text begins {words:?}"
    );
    assert!(
        PAGE.contains(&format!("const SERVER_ENDED = '{words}: ';")),
        "explainFailure reads {words:?}"
    );
}

/// A refused licence and a licensing exchange that broke off
/// (docs/design/2026-12-28-remote-desktop-licensing.md): every error of
/// `protocol/lic` begins as the page reads it, the two refusals by the codes
/// MS-RDPBCGR 2.2.1.12.1.3 gives them; and the three ends that say the
/// licence the client keeps is no good are the ones its keeper drops it by.
#[test]
fn the_page_reads_a_licensing_refusal_by_cores_words() {
    for file in LICENSING {
        let code = file.split("\n#[cfg(test)]").next().expect("some");
        for (_, said) in code
            .match_indices("RdpError::Protocol(")
            .map(|(at, _)| (at, &code[at..]))
        {
            let text = said.split('"').nth(1).expect("a text");
            assert!(
                text.starts_with("licensing: ") || text.starts_with("licensing failed: "),
                "{text}"
            );
        }
    }
    assert!(LICENSING[0].contains("\"licensing failed: dwErrorCode=0x{code:08x} "));
    for code in ["0x00000006", "0x00000008"] {
        assert!(PAGE.contains(&format!("'licensing failed: dwErrorCode={code}'")));
    }
    for name in [
        "ERRINFO_LICENSE_HWID_DOESNT_MATCH_LICENSE",
        "ERRINFO_LICENSE_BAD_CLIENT_LICENSE",
        "ERRINFO_LICENSE_CANT_UPGRADE_LICENSE",
    ] {
        assert!(
            ERROR_INFO.contains(name) && STORE.contains(&format!("'{name}'")),
            "{name}"
        );
    }
}

/// DEC-REQ-003: `check_requested_protocols` refuses a Server Core Data whose
/// echo is not what the X.224 Connection Request asked for. Read in that
/// function alone, since login.rs's unit test spells the text too.
#[test]
fn the_page_reads_a_changed_protocol_echo_by_cores_words() {
    let words = "Server Core Data echoes requested protocols";
    let check = LOGIN
        .split_once("fn check_requested_protocols(")
        .and_then(|(_, rest)| rest.split_once("\n}\n"))
        .map(|(body, _)| body)
        .expect("login.rs has check_requested_protocols");
    assert!(
        check.contains("RdpError::Protocol(format!(") && check.contains(&format!("\"{words} 0x")),
        "check_requested_protocols' refusal begins {words:?}"
    );
    assert!(PAGE.contains(words), "explainFailure reads {words:?}");
}

/// A server that opens no single programs ends the login in core's words,
/// which the card has its own for
/// (docs/design/2026-12-28-one-program-in-the-tab.md, 5).
#[test]
fn the_page_reads_a_server_with_no_single_programs_by_cores_words() {
    let core = include_str!("../src/client/program.rs");
    let words = core
        .split("const NO_SINGLE_PROGRAMS: &str = \"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("core's words");
    assert!(PAGE.contains(&format!("'{words}'")), "{words:?}");
}
