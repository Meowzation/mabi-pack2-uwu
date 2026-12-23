use crate::common::OpenPack;
use anyhow::Error;
use std::fs::OpenOptions;
use std::io::{self, Write};

pub fn list_entries_for_file(fname: &str, salt: Option<&str>) -> Result<Vec<String>, Error> {
    let pack = OpenPack::open(fname, salt)?;
    Ok(pack.entries.into_iter().map(|e| e.name).collect())
}

pub fn run_list(fname: &str, output: Option<&str>, salt: Option<&str>) -> Result<(), Error> {
    let entries = list_entries_for_file(fname, salt)?;

    let output_stream: Result<Box<dyn Write>, Error> =
        output.map_or(Ok(Box::new(io::stdout())), |path| {
            OpenOptions::new()
                .create(true)
                .write(true)
                .append(true)
                .open(path)
                .map(|f| Box::new(f) as Box<dyn Write>)
                .map_err(Error::new)
        });
    let mut output_stream = output_stream?;

    entries.iter().for_each(|e| {
        writeln!(output_stream, "{}", e).unwrap();
    });
    Ok(())
}
