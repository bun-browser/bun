//! A snapshot export or confirmed restore restarts the desktop.
//! Keep the site data in an anonymous pipe, never in argv, the environment or
//! a temporary plaintext file. The child waits for the old event loop to end.
use super::settings::TransferNotice;
use crate::profile::{checksum, Profile, SiteData, TRANSFER_LIMIT};
use anyhow::{ensure, Context, Result};
use ring::rand::{SecureRandom, SystemRandom};
use std::{
    io::{Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
};

pub(super) struct Restart {
    child: Child,
    pub digest: Vec<u8>,
}

impl Restart {
    /// Run off the GUI thread. If preparation or the transaction fails, the
    /// waiting child is discarded without opening any windows.
    pub fn prepare(root: &Path, sites: SiteData, notice: TransferNotice) -> Result<Self> {
        let mut nonce = [0; 16];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| anyhow::anyhow!("could not prepare a snapshot restart"))?;
        let bytes = serde_json::to_vec(&(nonce, sites, notice))?;
        ensure!(
            bytes.len() <= TRANSFER_LIMIT,
            "too much site data to resume"
        );
        let mut pending = Self {
            digest: checksum(&bytes),
            child: command(root)?.stdin(Stdio::piped()).spawn()?,
        };
        let pipe = pending
            .child
            .stdin
            .as_mut()
            .context("missing restart pipe")?;
        pipe.write_all(&bytes)?;
        Ok(pending)
    }

    pub fn finish(mut self) -> Result<()> {
        let mut pipe = self.child.stdin.take().context("missing restart pipe")?;
        pipe.write_all(&[1])?;
        drop(pipe);
        #[cfg(all(test, target_arch = "x86_64", any(windows, target_os = "linux")))]
        super::controls_test::RESTARTED.store(true, std::sync::atomic::Ordering::Release);
        #[cfg(test)]
        ensure!(self.child.wait()?.success(), "restarted desktop failed");
        Ok(())
    }

    pub fn receive(db: &Profile) -> Result<(SiteData, TransferNotice)> {
        let mut bytes = Vec::new();
        std::io::stdin()
            .lock()
            .take(TRANSFER_LIMIT as u64 + 2)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.pop() == Some(1) && bytes.len() <= TRANSFER_LIMIT,
            "incomplete snapshot restart"
        );
        db.consume_restart(&bytes)?;
        let (_, sites, notice): ([u8; 16], SiteData, TransferNotice) =
            serde_json::from_slice(&bytes)?;
        sites.validate()?;
        Ok((sites, notice))
    }
}

impl Drop for Restart {
    fn drop(&mut self) {
        if self.child.stdin.is_some() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn command(root: &Path) -> Result<Command> {
    #[cfg(all(test, target_arch = "x86_64", any(windows, target_os = "linux")))]
    {
        let _ = root;
        Ok(super::controls_test::restart_command())
    }
    #[cfg(not(all(test, target_arch = "x86_64", any(windows, target_os = "linux"))))]
    {
        let mut command = Command::new(std::env::current_exe()?);
        command
            .arg("--profile-dir")
            .arg(root)
            .arg("--resume-transfer");
        Ok(command)
    }
}
