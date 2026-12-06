mod usecases;

use std::{
    collections::HashMap,
    io::{self, Read, Write},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc as std_mpsc,
    },
};

use tokio::sync::mpsc;
use uuid::Uuid;

use super::domain::{PtyControl, PtyPort};

#[derive(Clone)]
pub struct TerminalTab {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub running: bool,
}

struct RunningTab {
    tab: TerminalTab,
    control: Mutex<Box<dyn PtyControl>>,
    writer_tx: Mutex<Option<std_mpsc::Sender<Vec<u8>>>>,
    running: Arc<AtomicBool>,
}

pub struct TerminalService {
    port: Box<dyn PtyPort>,
    tabs: Mutex<HashMap<String, Arc<RunningTab>>>,
}

impl TerminalService {
    pub(super) fn new(port: Box<dyn PtyPort>) -> Self {
        Self {
            port,
            tabs: Mutex::new(HashMap::new()),
        }
    }

    pub fn open(
        &self,
        project_id: &str,
        cwd: &Path,
        cols: u16,
        rows: u16,
    ) -> io::Result<(TerminalTab, mpsc::Receiver<Vec<u8>>)> {
        if !cwd.is_absolute() || !cwd.is_dir() || !cwd.join(".git").exists() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "repository_missing",
            ));
        }
        let mut pty = self.port.open(cwd, cols, rows)?;
        let mut tabs = self
            .tabs
            .lock()
            .map_err(|_| io::Error::other("terminal state unavailable"))?;
        let tab = TerminalTab {
            id: Uuid::new_v4().to_string(),
            project_id: project_id.into(),
            title: "Terminal".into(),
            running: true,
        };
        let running = Arc::new(AtomicBool::new(true));
        let (sender, receiver) = mpsc::channel(32);
        let (write_tx, write_rx) = std_mpsc::channel::<Vec<u8>>();
        tabs.insert(
            tab.id.clone(),
            Arc::new(RunningTab {
                tab: tab.clone(),
                control: Mutex::new(pty.control),
                writer_tx: Mutex::new(Some(write_tx)),
                running: running.clone(),
            }),
        );
        let writer_running = running.clone();
        std::thread::spawn(move || {
            let mut writer = pty.writer;
            while let Ok(bytes) = write_rx.recv() {
                if writer.write_all(&bytes).is_err() || writer.flush().is_err() {
                    break;
                }
            }
            writer_running.store(false, Ordering::Release);
        });
        std::thread::spawn(move || {
            let mut buffer = [0; 8192];
            while let Ok(size) = pty.reader.read(&mut buffer) {
                if size == 0 || sender.blocking_send(buffer[..size].to_vec()).is_err() {
                    break;
                }
            }
            running.store(false, Ordering::Release);
        });
        Ok((tab, receiver))
    }

    fn tab_handle(&self, project: &str, id: &str) -> io::Result<Arc<RunningTab>> {
        let tabs = self
            .tabs
            .lock()
            .map_err(|_| io::Error::other("terminal state unavailable"))?;
        tabs.get(id)
            .filter(|t| t.tab.project_id == project && t.running.load(Ordering::Acquire))
            .cloned()
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    pub fn write(&self, project: &str, id: &str, bytes: &[u8]) -> io::Result<()> {
        let tab = self.tab_handle(project, id)?;
        let guard = tab
            .writer_tx
            .lock()
            .map_err(|_| io::Error::other("terminal writer unavailable"))?;
        let Some(tx) = guard.as_ref() else {
            return Err(io::ErrorKind::BrokenPipe.into());
        };
        tx.send(bytes.to_vec())
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }

    pub fn resize(&self, project: &str, id: &str, cols: u16, rows: u16) -> io::Result<()> {
        let tab = self.tab_handle(project, id)?;
        tab.control
            .lock()
            .map_err(|_| io::Error::other("terminal state unavailable"))?
            .resize(cols, rows)
    }

    pub fn close(&self, project: &str, id: &str) -> io::Result<()> {
        let removed = {
            let mut tabs = self
                .tabs
                .lock()
                .map_err(|_| io::Error::other("terminal state unavailable"))?;
            if !tabs
                .get(id)
                .is_some_and(|tab| tab.tab.project_id == project)
            {
                return Ok(());
            }
            tabs.remove(id)
        };
        if let Some(tab) = removed {
            if let Ok(mut tx) = tab.writer_tx.lock() {
                tx.take();
            }
            if tab.running.swap(false, Ordering::AcqRel) {
                tab.control
                    .lock()
                    .map_err(|_| io::Error::other("terminal state unavailable"))?
                    .close()?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::domain::Pty;
    use super::*;
    use std::collections::VecDeque;
    use std::sync::mpsc as sync_mpsc;
    use std::time::Duration;

    struct BlockingPtyPort {
        tabs: Mutex<VecDeque<(Option<sync_mpsc::Receiver<()>>, Arc<Mutex<Vec<u8>>>, sync_mpsc::Receiver<()>)>>,
    }

    struct BlockingControl;
    impl PtyControl for BlockingControl {
        fn resize(&self, _: u16, _: u16) -> io::Result<()> {
            Ok(())
        }
        fn close(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct BlockingWriter {
        release: Option<sync_mpsc::Receiver<()>>,
        written: Arc<Mutex<Vec<u8>>>,
    }

    impl Write for BlockingWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if let Some(rx) = self.release.take() {
                let _ = rx.recv_timeout(Duration::from_secs(2));
            }
            self.written.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct HoldReader(sync_mpsc::Receiver<()>);
    impl Read for HoldReader {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            let _ = self.0.recv();
            Ok(0)
        }
    }

    impl PtyPort for BlockingPtyPort {
        fn open(&self, _: &Path, _: u16, _: u16) -> io::Result<Pty> {
            let (release, written, hold_rx) = self.tabs.lock().unwrap().pop_front().unwrap();
            Ok(Pty {
                control: Box::new(BlockingControl),
                reader: Box::new(HoldReader(hold_rx)),
                writer: Box::new(BlockingWriter { release, written }),
            })
        }
    }

    #[test]
    fn blocked_write_does_not_freeze_other_tabs_or_close_and_keeps_fifo_order() {
        let (unblock_tx, unblock_rx) = sync_mpsc::channel();
        let (hold_tx1, hold_rx1) = sync_mpsc::channel();
        let (hold_tx2, hold_rx2) = sync_mpsc::channel();
        let tab1_written = Arc::new(Mutex::new(Vec::new()));
        let tab2_written = Arc::new(Mutex::new(Vec::new()));
        let service = TerminalService::new(Box::new(BlockingPtyPort {
            tabs: Mutex::new(VecDeque::from([
                (Some(unblock_rx), tab1_written.clone(), hold_rx1),
                (None, tab2_written.clone(), hold_rx2),
            ])),
        }));
        let repo = std::env::temp_dir().join(format!("term-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(repo.join(".git")).unwrap();

        let (tab1, _) = service.open("proj", &repo, 80, 24).unwrap();
        let (tab2, _) = service.open("proj", &repo, 80, 24).unwrap();

        // Tab 1's writer blocks on the first write, but write/close on Tab 2 and close on Tab 1 must not freeze.
        service.write("proj", &tab1.id, b"echo 1").unwrap();
        service.write("proj", &tab1.id, b"\r").unwrap();
        service.write("proj", &tab2.id, b"echo 2\r").unwrap();
        service.close("proj", &tab1.id).unwrap();
        let _ = unblock_tx.send(());

        let mut ok = false;
        for _ in 0..100 {
            let b1 = tab1_written.lock().unwrap();
            let b2 = tab2_written.lock().unwrap();
            if b1.as_slice() == b"echo 1\r" && b2.as_slice() == b"echo 2\r" {
                ok = true;
                break;
            }
            drop(b1);
            drop(b2);
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(hold_tx1);
        drop(hold_tx2);
        let _ = std::fs::remove_dir_all(&repo);
        assert!(
            ok,
            "expected tab1=b\"echo 1\\r\" tab2=b\"echo 2\\r\", got tab1={:?} tab2={:?}",
            *tab1_written.lock().unwrap(),
            *tab2_written.lock().unwrap()
        );
    }
}
