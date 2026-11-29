//! The socket: a Unix socket in a 0700 folder (a stale file left by a host that was killed is checked for and removed, under the
//! lock), or on Windows a named pipe with an access list of one (the current user's SID), the first instance claimed, and remote
//! clients refused.

use std::io;

use grayling_protocol::paths::{Paths, Socket};
use tokio::io::{AsyncRead, AsyncWrite};

pub trait Duplex: AsyncRead + AsyncWrite + Unpin + Send + 'static {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + 'static> Duplex for T {}
pub type BoxStream = Box<dyn Duplex>;

#[derive(Debug)]
pub enum BindError {
    /// Something answers on the socket already.
    InUse,
    Io(io::Error),
}

impl From<io::Error> for BindError {
    fn from(e: io::Error) -> Self {
        BindError::Io(e)
    }
}

impl std::fmt::Display for BindError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BindError::InUse => write!(f, "another engine host answers on the socket"),
            BindError::Io(e) => write!(f, "{e}"),
        }
    }
}

// ---- Unix ---------------------------------------------------------------------------------------------------------------

#[cfg(unix)]
pub struct Listener {
    inner: tokio::net::UnixListener,
    path: std::path::PathBuf,
}

#[cfg(unix)]
impl Listener {
    /// Binds the socket. Call it holding the lock: a socket file that nothing answers on is then left over from a host that
    /// ended without removing it, and is removed.
    pub fn bind(paths: &Paths) -> Result<Listener, BindError> {
        use std::os::unix::fs::{FileTypeExt, PermissionsExt};
        let Socket::Unix(path) = &paths.socket else { return Err(BindError::Io(io::Error::other("a pipe name on Unix"))) };
        if let Some(dir) = path.parent() {
            crate::lock::private_dir(dir)?;
        }
        match std::fs::symlink_metadata(path) {
            Ok(md) => {
                if !md.file_type().is_socket() {
                    return Err(BindError::Io(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        format!("{} is there and is not a socket", path.display()),
                    )));
                }
                if std::os::unix::net::UnixStream::connect(path).is_ok() {
                    return Err(BindError::InUse);
                }
                std::fs::remove_file(path)?;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let inner = tokio::net::UnixListener::bind(path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        Ok(Listener { inner, path: path.clone() })
    }

    /// The next connection, from this person only (the folder is 0700 already; the check is a second lock on the door).
    pub async fn accept(&mut self) -> io::Result<BoxStream> {
        loop {
            let (s, _) = self.inner.accept().await?;
            #[allow(unsafe_code)]
            // SAFETY: getuid has no arguments and cannot fail.
            let me = unsafe { libc::getuid() };
            match s.peer_cred() {
                Ok(c) if c.uid() == me => return Ok(Box::new(s)),
                _ => continue,
            }
        }
    }

    /// Removes the socket file (while the lock is still held, so that the next host's is not removed).
    pub fn close(self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

// ---- Windows ------------------------------------------------------------------------------------------------------------

#[cfg(windows)]
pub struct Listener {
    name: String,
    next: Option<tokio::net::windows::named_pipe::NamedPipeServer>,
    sd: Descriptor,
}

/// A security descriptor made from SDDL text: freed when dropped.
#[cfg(windows)]
struct Descriptor(*mut std::ffi::c_void);

#[cfg(windows)]
#[allow(unsafe_code)]
// SAFETY: the pointer is a block of memory that only this value owns, read by the system while pipes are created.
unsafe impl Send for Descriptor {}

#[cfg(windows)]
#[allow(unsafe_code)]
impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: made by ConvertStringSecurityDescriptorToSecurityDescriptorW, which says LocalFree frees it.
        unsafe {
            windows_sys::Win32::Foundation::LocalFree(self.0);
        }
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
impl Listener {
    /// A DACL that allows this user's SID and no one else (protected: nothing is inherited).
    fn descriptor(sid: &str) -> io::Result<Descriptor> {
        use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
        let sddl: Vec<u16> = format!("D:P(A;;GA;;;{sid})").encode_utf16().chain(std::iter::once(0)).collect();
        let mut sd = std::ptr::null_mut();
        // SAFETY: a NUL-ended wide string, and a place for the pointer it hands back.
        let ok =
            unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut sd, std::ptr::null_mut()) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Descriptor(sd))
    }

    fn create(&self, first: bool) -> io::Result<tokio::net::windows::named_pipe::NamedPipeServer> {
        use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
        let mut attrs = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.sd.0,
            bInheritHandle: 0,
        };
        // SAFETY: `attrs` lives through the call, and its descriptor is valid until `self` is dropped.
        unsafe {
            tokio::net::windows::named_pipe::ServerOptions::new()
                .first_pipe_instance(first)
                .reject_remote_clients(true)
                .create_with_security_attributes_raw(&self.name, (&mut attrs as *mut SECURITY_ATTRIBUTES).cast())
        }
    }

    pub fn bind(paths: &Paths) -> Result<Listener, BindError> {
        let Socket::Pipe(name) = &paths.socket else { return Err(BindError::Io(io::Error::other("a socket file on Windows"))) };
        let sid = grayling_protocol::paths::current_user()?;
        let mut l = Listener { name: name.clone(), next: None, sd: Listener::descriptor(&sid)? };
        match l.create(true) {
            Ok(s) => l.next = Some(s),
            // The first instance is somebody's already.
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => return Err(BindError::InUse),
            Err(e) => return Err(e.into()),
        }
        Ok(l)
    }

    pub async fn accept(&mut self) -> io::Result<BoxStream> {
        loop {
            let server = match self.next.take() {
                Some(s) => s,
                None => self.create(false)?,
            };
            // A client that came and went before it was taken up is not the end: another instance waits for the next.
            if server.connect().await.is_err() {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                continue;
            }
            self.next = Some(self.create(false)?);
            return Ok(Box::new(server));
        }
    }

    pub fn close(self) {}
}
