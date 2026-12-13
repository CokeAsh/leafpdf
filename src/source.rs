use super::Result;
use std::{
    env, num::NonZeroU16, fs::{self, File, OpenOptions}, io::{self, IsTerminal, Read},
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    path::{Path, PathBuf}, process::{Command, Stdio},
};

// A remote path and a pipe are downloaded once. Keep their anonymous file
// alive until both the viewer and prefetch thread have released the PDF.
pub enum Source {
    Local(PathBuf),
    Download(File),
}

impl Source {
    pub fn open(path:PathBuf, port:Option<NonZeroU16>) -> Result<Self> {
        if let Some(port) = port {
            let (host,remote) = path.to_str().and_then(remote_path)
                .ok_or("-P requires a remote PDF: user@host:path.pdf")?;
            return Ok(Self::Download(fetch(host,remote,Some(port))?));
        }
        if path == Path::new("-") {
            let input = io::stdin().lock();
            if input.is_terminal() { return Err("Pipe a PDF to standard input when using '-'".into()); }
            return Ok(Self::Download(copy_pdf(input)?));
        }
        // Existing local files win, including filenames containing a colon.
        if !path.exists() {
            if let Some((host,remote)) = path.to_str().and_then(remote_path) {
                return Ok(Self::Download(fetch(host,remote,None)?));
            }
        }
        Ok(Self::Local(fs::canonicalize(path)?))
    }

    pub fn path(&self) -> PathBuf {
        match self {
            Self::Local(path) => path.clone(),
            Self::Download(file) => {
                let root = if cfg!(target_os="macos") { "/dev/fd" } else { "/proc/self/fd" };
                PathBuf::from(format!("{root}/{}",file.as_raw_fd()))
            }
        }
    }
}

fn remote_path(spec:&str) -> Option<(&str,&str)> {
    let (host, path) = spec.split_once(':')?;
    if host.is_empty() || host.starts_with('-') || host == "." || host == ".."
        || !host.bytes().all(|b| b.is_ascii_alphanumeric() || b"@._-".contains(&b)) {
        return None;
    }
    Some((host,path))
}

fn fetch(host:&str, path:&str, port:Option<NonZeroU16>) -> Result<File> {
    if path.is_empty() { return Err("Missing PDF path after ':'".into()); }
    // OpenSSH sends a command string to the remote shell. Quote the entire
    // path as a literal, including spaces, apostrophes and shell metacharacters.
    let literal = path.strip_prefix("~/").unwrap_or(path).replace('\'', "'\\''");
    eprintln!("Downloading PDF from {host}…");
    let mut cmd = Command::new("ssh");
    cmd.arg("-T");
    if let Some(port) = port { cmd.arg("-p").arg(port.to_string()); }
    let mut ssh = cmd.args(["--",host])
        .arg(format!("cat < '{literal}'"))
        .stdin(Stdio::null()).stdout(Stdio::piped()).spawn()
        .map_err(|e| format!("Cannot start ssh: {e}"))?;
    let file = copy_pdf(ssh.stdout.take().expect("piped SSH stdout"));
    let status = ssh.wait()?;
    if !status.success() {
        return Err(format!("SSH transfer from {host} failed ({status})").into());
    }
    file
}

fn copy_pdf(mut input:impl Read) -> Result<File> {
    let path = env::temp_dir().join(format!("leafpdf-{}-{}.tmp",std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos()));
    let mut file = OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&path)?;
    fs::remove_file(path)?;
    if io::copy(&mut input,&mut file)? == 0 { return Err("No PDF received".into()); }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recognizes_ssh_aliases_and_local_paths() {
        assert_eq!(remote_path("work:report.pdf"), Some(("work","report.pdf")));
        assert_eq!(remote_path("me@host:~/a:b.pdf"), Some(("me@host","~/a:b.pdf")));
        for local in ["./host:file.pdf","/tmp/a:b.pdf","file.pdf","-bad:name","a b:c"] {
            assert_eq!(remote_path(local),None);
        }
    }
}
