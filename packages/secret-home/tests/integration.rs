use pn_secret_home::{CredentialError, Error, OperationsProtection};
use rustix::process::{Resource, Rlimit};

/// An isolated child lowers the kernel memlock limit after bootstrap: acquisition
/// refuses Lock rather than creating an unlocked home, and a budget above the
/// lowered limit also refuses. The parent requires successful child assertions.
/// ´claim:crypto:home-lock-failure-never-degrades´
/// ´test:integration:kernel-limits´
#[test]
fn kernel_limits() {
    if std::env::var_os("PN_SECRET_HOME_LIMIT_CHILD").is_some() {
        let protection = OperationsProtection::for_credential().unwrap();
        rustix::process::setrlimit(
            Resource::Memlock,
            Rlimit {
                current: Some(0),
                maximum: Some(0),
            },
        )
        .unwrap();
        assert_eq!(protection.credential().unwrap_err(), CredentialError::Home(Error::Lock));
        assert_eq!(OperationsProtection::for_credential().unwrap_err(), Error::Budget);
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "kernel_limits", "--nocapture"])
        .env("PN_SECRET_HOME_LIMIT_CHILD", "1")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}
