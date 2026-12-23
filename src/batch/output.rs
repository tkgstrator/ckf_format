//! 出力先。ファイルは同じディレクトリの一時ファイルに書き、成功時だけ目的の名前にする。

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use tempfile::NamedTempFile;

pub(super) enum Output {
    Stdout(io::Stdout),
    File { temp: NamedTempFile, path: PathBuf },
}

impl Output {
    pub(super) fn create(path: Option<&Path>) -> Result<Self> {
        let Some(path) = path else {
            return Ok(Self::Stdout(io::stdout()));
        };
        // リンク切れの symlink も既存とみなす。競合は commit 時にもう一度検出される。
        ensure!(path.symlink_metadata().is_err(), "output already exists: {}", path.display());
        let dir = match path.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => dir,
            _ => Path::new("."),
        };
        let mut builder = tempfile::Builder::new();
        builder.prefix(".ckf-batch-").suffix(".tmp");
        // 既定の 0600 ではなく、通常のファイルと同じく umask に従わせる。
        #[cfg(unix)]
        builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
        let temp = builder.tempfile_in(dir).with_context(|| format!("cannot create {}", path.display()))?;
        Ok(Self::File { temp, path: path.to_path_buf() })
    }

    pub(super) fn write(&mut self, data: &[u8]) -> Result<()> {
        match self {
            Self::Stdout(out) => out.write_all(data).context("cannot write to stdout"),
            Self::File { temp, path } => {
                temp.as_file_mut().write_all(data).with_context(|| format!("cannot write {}", path.display()))
            }
        }
    }

    /// 出力を確定する。呼ばずに drop するとファイルは残らない。
    pub(super) fn commit(self) -> Result<()> {
        match self {
            Self::Stdout(mut out) => out.flush().context("cannot write to stdout"),
            Self::File { temp, path } => {
                temp.as_file().sync_all().with_context(|| format!("cannot write {}", path.display()))?;
                temp.persist_noclobber(&path)
                    .map_err(|err| err.error)
                    .with_context(|| format!("cannot create {}", path.display()))?;
                Ok(())
            }
        }
    }
}
