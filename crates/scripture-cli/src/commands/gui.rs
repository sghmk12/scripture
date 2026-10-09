use std::path::PathBuf;
use std::process::{Command, Stdio};

use crate::cli::GuiArgs;
use crate::ctx::Ctx;
use crate::exit::{OK, USAGE, fail};

pub fn run(ctx: &Ctx, args: GuiArgs) -> anyhow::Result<u8> {
    let target = match &args.path {
        Some(p) => p.clone(),
        None => ctx.spec_root().unwrap_or_else(|_| ctx.cwd.clone()),
    };
    let exe = find_desktop().ok_or_else(|| {
        fail(
            USAGE,
            "scripture-desktop is not installed. Install it from a release archive, or: \
             cargo install --git https://github.com/sghmk12/scripture scripture-desktop --locked",
        )
    })?;
    let mut cmd = Command::new(exe);
    cmd.arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.spawn()
        .map_err(|e| fail(USAGE, format!("could not start scripture-desktop: {e}")))?;
    Ok(OK)
}

fn find_desktop() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "scripture-desktop.exe"
    } else {
        "scripture-desktop"
    };
    if let Ok(me) = std::env::current_exe()
        && let Some(dir) = me.parent()
    {
        let sibling = dir.join(name);
        if sibling.is_file() {
            return Some(sibling);
        }
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}
