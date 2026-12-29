//! Convert a stream of little-endian, padded 44-index views to local features.
use alex::nnue::{geometry, INPUTS, MAX_ACTIVE};
use std::io::{self, BufWriter, Read, Write};

pub fn convert(threats: bool) -> Result<(), Box<dyn std::error::Error>> {
    let mut input = io::stdin().lock();
    let mut output = BufWriter::new(io::stdout().lock());
    let mut row = [0; 2 * MAX_ACTIVE];
    while input.read(&mut row[..1])? != 0 {
        input.read_exact(&mut row[1..])?;
        let view: [usize; MAX_ACTIVE] =
            std::array::from_fn(|i| u16::from_le_bytes([row[i * 2], row[i * 2 + 1]]) as usize);
        let n = view.iter().position(|&i| i == INPUTS).unwrap_or(MAX_ACTIVE);
        if view[..n].iter().any(|&i| i >= INPUTS) || view[n..].iter().any(|&i| i != INPUTS) {
            return Err("Malformed feature row".into());
        }
        let data = geometry::encode(&view[..n], threats)?;
        for i in &data[..if threats { geometry::SLOTS } else { 20 }] {
            output.write_all(&i.to_le_bytes())?;
        }
    }
    output.flush()?;
    Ok(())
}
