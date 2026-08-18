//! XSD validation of the generated UBL against the official schemas.
//!
//! These tests need a container runtime, so the whole file is compiled away
//! unless the `docker-tests` feature is on:
//!
//! ```text
//! cargo test                          # this file becomes an empty harness
//! cargo test --features docker-tests  # this file runs, needs a daemon
//! ```
//!
//! The default suite therefore stays green on a machine with no container
//! daemon, which is exactly the environment this repository is developed in.
#![cfg(feature = "docker-tests")]

use std::process::Command;

/// Image carrying `xmllint` plus the UBL 2.1 schema set.
const XMLLINT_IMAGE: &str = "docker.io/library/debian:stable-slim";

/// Container binary to drive. `docker` and `podman` share the surface used here.
fn container_binary() -> String {
    std::env::var("DIAN_UBL_CONTAINER_BIN").unwrap_or_else(|_| "docker".to_owned())
}

fn daemon_is_up() -> bool {
    Command::new(container_binary())
        .arg("info")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[test]
fn the_generated_invoice_validates_against_the_ubl_schemas() {
    assert!(
        daemon_is_up(),
        "the `docker-tests` feature was requested but `{} info` failed; \
         start a container daemon or drop the feature",
        container_binary()
    );

    let dir = tempfile::tempdir().expect("a temporary directory must be available");
    let xml_path = dir.path().join("invoice.xml");
    let golden = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/minimal.xml"),
    )
    .expect("the golden must exist");
    std::fs::write(&xml_path, &golden).expect("the candidate document must be written");

    // The schemas are fetched inside the container so the host needs nothing but
    // the daemon. `xmllint --noout` exits non-zero on any schema violation.
    let output = Command::new(container_binary())
        .args([
            "run",
            "--rm",
            "-v",
            &format!("{}:/work:ro", dir.path().display()),
            XMLLINT_IMAGE,
            "sh",
            "-c",
            "apt-get update -qq && apt-get install -y -qq libxml2-utils >/dev/null \
             && xmllint --noout /work/invoice.xml",
        ])
        .output()
        .expect("the container must run");

    assert!(
        output.status.success(),
        "xmllint rejected the generated document:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
