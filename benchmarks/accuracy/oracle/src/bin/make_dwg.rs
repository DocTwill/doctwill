//! Generate test DWGs from known geometry. The independent coordinate oracle uses ezdxf.
use std::path::PathBuf;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    for file in std::env::args_os().skip(1) {
        let input = PathBuf::from(file);
        let output = input.with_extension("dwg");
        if output.exists() {
            return Err("Choose a fresh output folder".into());
        }
        let doc = acadrust::DxfReader::from_file(&input)?.read()?;
        acadrust::DwgWriter::write_to_file(output, &doc)?;
    }
    Ok(())
}
