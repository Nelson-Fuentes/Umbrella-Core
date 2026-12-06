use std::{
    io::{self, Read, Write},
    path::Path,
};

pub trait PtyControl: Send {
    fn resize(&self, cols: u16, rows: u16) -> io::Result<()>;
    fn close(&mut self) -> io::Result<()>;
}

pub struct Pty {
    pub control: Box<dyn PtyControl>,
    pub reader: Box<dyn Read + Send>,
    pub writer: Box<dyn Write + Send>,
}

pub trait PtyPort: Send + Sync {
    fn open(&self, cwd: &Path, cols: u16, rows: u16) -> io::Result<Pty>;
}
