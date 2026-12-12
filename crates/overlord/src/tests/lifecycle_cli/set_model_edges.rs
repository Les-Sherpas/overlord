//! The SIGTERM seam `set-model` and `restart` stop an agent through.

use crate::swarm::set_model::{sigterm, stop_timeout};

#[test]
fn sigterm_refuses_a_pid_that_is_no_process_and_the_stop_wait_is_bounded() {
    assert_eq!(sigterm(0).unwrap_err().message(), "pid 0 is no process");
    assert_eq!(
        sigterm(u32::MAX).unwrap_err().message(),
        format!("pid {} out of range", u32::MAX)
    );
    assert_eq!(stop_timeout(), 30.0);
}
