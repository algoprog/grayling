//! The lock on `<data>/engine.lock`: held for as long as the host lives, so that there is one host per person and computer.
//! The kernel lets go of it when the process ends, however it ends (a kill -9 included).

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;

use fs4::FileExt;

pub struct Lock {
    file: File,
}

pub enum Acquired {
    Held(Lock),
    /// Another process holds it.
    Busy,
}

/// A folder only this person may enter (0700 on Unix); made when it is not there. On Unix a folder that is another person's is
/// refused, and one of ours that is open to others is closed.
pub fn private_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
        fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        let md = fs::symlink_metadata(dir)?;
        if !md.is_dir() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{} is not a folder", dir.display())));
        }
        #[allow(unsafe_code)]
        // SAFETY: getuid has no arguments and cannot fail.
        let me = unsafe { libc::getuid() };
        if md.uid() != me {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{} belongs to another user", dir.display())));
        }
        if md.mode() & 0o077 != 0 {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(dir)
    }
}

/// Takes the lock without waiting. The file is made (0600) when it is not there.
pub fn acquire(path: &Path) -> io::Result<Acquired> {
    if let Some(d) = path.parent() {
        private_dir(d)?;
    }
    let mut o = OpenOptions::new();
    o.create(true).read(true).write(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let file = o.open(path)?;
    // (Called as fs4's: newer std has a `try_lock` of its own, which the workspace's minimum Rust version does not.)
    match FileExt::try_lock(&file) {
        Ok(()) => Ok(Acquired::Held(Lock { file })),
        Err(fs4::TryLockError::WouldBlock) => Ok(Acquired::Busy),
        Err(fs4::TryLockError::Error(e)) => Err(e),
    }
}

impl Lock {
    /// Lets go of it now (it is let go of when the process ends anyway).
    pub fn release(self) {
        let _ = FileExt::unlock(&self.file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_holder_at_a_time() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("data/engine.lock");
        let Acquired::Held(first) = acquire(&p).unwrap() else { panic!("first") };
        assert!(matches!(acquire(&p).unwrap(), Acquired::Busy));
        first.release();
        assert!(matches!(acquire(&p).unwrap(), Acquired::Held(_)));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(fs::metadata(p.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        }
    }
}
