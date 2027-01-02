//! SSH stream ownership and bounded tunnel teardown.
#[cfg(target_os = "ios")]
pub(super) struct SshStream {
    pub(super) stream: sheprd_client::Stream,
    pub(super) tunnel: herdr_ssh::Tunnel,
}
/// Ends the link's tunnel with the SDK's teardown receipt, never by dropping
/// it alone, and records only the fixed outcome. This runs on the thread that
/// drops the core client (never the UI thread) and waits at most the SDK's
/// own teardown bounds.
#[cfg(target_os = "ios")]
impl Drop for SshStream {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
        crate::diagnostics::record(match crate::tunnel_end::end(&self.tunnel) {
            crate::tunnel_end::Ended::Complete => "core_teardown_complete",
            crate::tunnel_end::Ended::Unproven => "core_teardown_unproven",
        });
    }
}
#[cfg(target_os = "ios")]
impl super::start_failure::Exits for SshStream {
    fn wait_exit(&self, timeout: std::time::Duration) -> Option<herdr_ssh::TunnelExit> {
        self.tunnel.wait_exit(timeout)
    }
}
#[cfg(target_os = "ios")]
impl std::io::Read for SshStream {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        std::io::Read::read(&mut self.stream, bytes)
    }
}
#[cfg(target_os = "ios")]
impl std::io::Write for SshStream {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        std::io::Write::write(&mut self.stream, bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        std::io::Write::flush(&mut self.stream)
    }
}
