//! The caller owns both the input and the scratch space. No CSV data in
//! parser errors, and no internal buffered reader retaining passwords.
use anyhow::{bail, ensure, Result};
use csv_core::{ReadRecordResult, Reader};
use zeroize::Zeroizing;

pub(crate) fn rows(mut data: &[u8], mut visit: impl FnMut(&[&str]) -> Result<()>) -> Result<()> {
    let mut parser = Reader::new();
    let mut row = Zeroizing::new(vec![0u8; 65536]);
    let mut ends = [0; 32];
    let mut fields = [""; 32];
    while !data.is_empty() {
        let (status, used, written, mut n) = parser.read_record(data, &mut row, &mut ends);
        ensure!(used > 0, "Invalid CSV");
        data = &data[used..];
        if status == ReadRecordResult::InputEmpty && data.is_empty() {
            let (last, _, _, count) = parser.read_record(&[], &mut row[written..], &mut ends[n..]);
            if last == ReadRecordResult::End {
                break;
            }
            ensure!(last == ReadRecordResult::Record, "Incomplete CSV");
            n += count;
        } else if status != ReadRecordResult::Record {
            bail!("CSV row exceeds limits");
        }
        let mut start = 0;
        for (i, &end) in ends[..n].iter().enumerate() {
            fields[i] = std::str::from_utf8(&row[start..end])
                .map_err(|_| anyhow::anyhow!("CSV must be UTF-8"))?;
            start = end;
        }
        visit(&fields[..n])?;
        fields = [""; 32];
    }
    Ok(())
}
