use std::{os::unix::process::CommandExt, process::Command};

pub fn detach(command: &mut Command) {
    command.process_group(0);
}

pub fn same_user(stream: &interprocess::local_socket::Stream) -> std::io::Result<()> {
    use interprocess::local_socket::prelude::*;
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    // The kernel supplies the peer UID; don't trust a value sent over the connection.
    if stream.peer_creds()?.euid() == Some(unsafe { geteuid() }) {
        Ok(())
    } else {
        Err(std::io::ErrorKind::PermissionDenied.into())
    }
}
