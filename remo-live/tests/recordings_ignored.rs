//! A session recording is the remote screen and is never committed: the
//! one place for it inside the checkout is `recordings/`, and git has to
//! ignore it (`docs/design/2026-11-17-the-test-suite.md`, 8).

#[test]
fn git_ignores_the_recordings_folder() {
    let ignore = concat!(env!("CARGO_MANIFEST_DIR"), "/../.gitignore");
    let text = std::fs::read_to_string(ignore).expect("the checkout's .gitignore");
    assert!(
        text.lines().any(|line| line.trim() == "/recordings/"),
        ".gitignore has no line `/recordings/`: recordings and the pictures made of them \
         would be offered for a commit"
    );
}
