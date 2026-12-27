use std::{
    mem::MaybeUninit,
    os::{
        fd::{AsFd, BorrowedFd},
        unix::ffi::OsStrExt,
    },
    path::Path,
};

use rustix::fs::inotify;

pub struct ConfigReloader {
    file_name: Vec<u8>,
    inotify_fd: rustix::fd::OwnedFd,
    wd: Option<i32>,
    buffer: Vec<MaybeUninit<u8>>,
}

impl ConfigReloader {
    pub fn init(path: &Path, failure_level: log::Level) -> Option<Self> {
        match Self::try_init_inotify(path) {
            Ok(reloader) => {
                log::debug!("using inotify to watch config: {}", path.display());
                Some(reloader)
            }
            Err(e) => {
                log::log!(
                    failure_level,
                    "failed to initialize inotify for {} ({e})",
                    path.display()
                );
                None
            }
        }
    }

    fn try_init_inotify(path: &Path) -> anyhow::Result<Self> {
        let file_name = path
            .file_name()
            .ok_or_else(|| anyhow::anyhow!("config path has no file name"))?
            .as_bytes()
            .to_vec();
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let inotify_fd =
            inotify::init(inotify::CreateFlags::NONBLOCK | inotify::CreateFlags::CLOEXEC)?;
        let wd = inotify::add_watch(
            &inotify_fd,
            parent,
            inotify::WatchFlags::CLOSE_WRITE
                | inotify::WatchFlags::MOVED_TO
                | inotify::WatchFlags::MOVE_SELF
                | inotify::WatchFlags::ONLYDIR,
        )?;

        Ok(Self {
            file_name,
            inotify_fd,
            wd: Some(wd),
            buffer: vec![MaybeUninit::uninit(); 4096],
        })
    }

    pub fn inotify_fd(&self) -> BorrowedFd<'_> {
        self.inotify_fd.as_fd()
    }

    pub fn is_watching(&self) -> bool {
        self.wd.is_some()
    }

    pub fn consume_inotify_events(&mut self) -> bool {
        let Self {
            file_name,
            inotify_fd,
            wd,
            buffer,
            ..
        } = self;

        let Some(wd_inner) = *wd else {
            return false;
        };

        let mut changed = false;
        let mut reader = inotify::Reader::new(&*inotify_fd, buffer);
        loop {
            match reader.next() {
                Ok(event) => {
                    let flags = event.events();
                    let watch_lost = event.wd() == wd_inner
                        && flags.intersects(
                            inotify::ReadFlags::IGNORED | inotify::ReadFlags::MOVE_SELF,
                        );
                    if watch_lost || flags.contains(inotify::ReadFlags::QUEUE_OVERFLOW) {
                        *wd = None;
                        break;
                    }

                    let is_config = event.wd() == wd_inner
                        && event
                            .file_name()
                            .is_some_and(|name| name.to_bytes() == file_name);
                    let is_complete_write = flags
                        .intersects(inotify::ReadFlags::CLOSE_WRITE | inotify::ReadFlags::MOVED_TO);
                    changed |= is_config && is_complete_write;
                }
                Err(rustix::io::Errno::INTR) => continue,
                Err(rustix::io::Errno::AGAIN) => break,
                Err(e) => {
                    log::error!("failed to read inotify events: {e}");
                    *wd = None;
                    break;
                }
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use std::{env, fs, path::PathBuf, time::Duration};

    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new() -> Self {
            let path = env::temp_dir().join(format!("which-key-reloader-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn consume_ready_events(reloader: &mut ConfigReloader) -> bool {
        let fd = reloader.inotify_fd();
        let mut fds = [PollFd::new(&fd, PollFlags::IN)];
        let timeout = Timespec::try_from(Duration::from_secs(1)).unwrap();
        poll(&mut fds, Some(&timeout)).unwrap();
        assert!(
            fds[0].revents().contains(PollFlags::IN),
            "timed out waiting for an inotify event"
        );
        reloader.consume_inotify_events()
    }

    #[test]
    fn inotify_detects_direct_write_and_ignores_other_files() {
        let dir = TestDir::new();
        let path = dir.path.join("config.kdl");
        fs::write(&path, "timeout 1000").unwrap();
        let mut reloader = ConfigReloader::try_init_inotify(&path).unwrap();

        fs::write(dir.path.join("other.kdl"), "timeout 2000").unwrap();
        assert!(!consume_ready_events(&mut reloader));
        assert!(reloader.is_watching());

        fs::write(&path, "timeout 3000").unwrap();
        assert!(consume_ready_events(&mut reloader));
        assert!(!reloader.consume_inotify_events());
        assert!(reloader.is_watching());
    }

    #[test]
    fn inotify_detects_atomic_replace() {
        let dir = TestDir::new();
        let path = dir.path.join("config.kdl");
        let temp = dir.path.join("config.kdl.tmp");
        fs::write(&path, "timeout 1000").unwrap();
        let mut reloader = ConfigReloader::try_init_inotify(&path).unwrap();

        fs::write(&temp, "timeout 2000").unwrap();
        fs::rename(&temp, &path).unwrap();
        assert!(consume_ready_events(&mut reloader));
    }

    #[test]
    fn inotify_detects_config_creation_after_parent_appears() {
        let dir = TestDir::new();
        let parent = dir.path.join("settings");
        let path = parent.join("config.kdl");
        assert!(ConfigReloader::init(&path, log::Level::Debug).is_none());

        fs::create_dir(&parent).unwrap();
        let mut reloader = ConfigReloader::init(&path, log::Level::Debug).unwrap();
        fs::write(&path, "timeout 1000").unwrap();
        assert!(consume_ready_events(&mut reloader));
        assert!(reloader.is_watching());
    }

    #[test]
    fn inotify_invalidates_watch_when_parent_is_removed() {
        let dir = TestDir::new();
        let parent = dir.path.join("settings");
        let path = parent.join("config.kdl");
        fs::create_dir(&parent).unwrap();
        let mut reloader = ConfigReloader::try_init_inotify(&path).unwrap();

        fs::remove_dir(&parent).unwrap();
        assert!(!consume_ready_events(&mut reloader));
        assert!(!reloader.is_watching());
    }

    #[test]
    fn inotify_can_watch_recreated_parent_after_move() {
        let dir = TestDir::new();
        let parent = dir.path.join("settings");
        let path = parent.join("config.kdl");
        fs::create_dir(&parent).unwrap();
        let mut reloader = ConfigReloader::try_init_inotify(&path).unwrap();

        fs::rename(&parent, dir.path.join("old-settings")).unwrap();
        assert!(!consume_ready_events(&mut reloader));
        assert!(!reloader.is_watching());
        drop(reloader);

        fs::create_dir(&parent).unwrap();
        let mut reloader = ConfigReloader::init(&path, log::Level::Debug).unwrap();
        fs::write(&path, "timeout 1000").unwrap();
        assert!(consume_ready_events(&mut reloader));
        assert!(reloader.is_watching());
    }
}
