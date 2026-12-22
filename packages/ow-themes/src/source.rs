use std::io;
/// Read-only, installation-relative presentation resources. A browser host
/// can supply the files from memory without emulating a local filesystem.
pub trait PackSource {
    fn read(&self, path: &str) -> io::Result<Vec<u8>>;
}

impl<F: Fn(&str) -> io::Result<Vec<u8>>> PackSource for F {
    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        self(path)
    }
}
