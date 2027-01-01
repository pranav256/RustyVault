use rusty_vault::agent::handle_line;
use std::io::{self, BufRead, Write};
use zeroize::Zeroizing;

const MAX_LINE_BYTES: usize = 64 * 1024;

fn main() {
    let Ok(token) = std::env::var("RAZKEEP_CLIENT_TOKEN") else {
        eprintln!("RAZKEEP_CLIENT_TOKEN is not configured");
        return;
    };
    let token = Zeroizing::new(token);
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let mut reader = stdin.lock();
    loop {
        let mut line = Vec::new();
        match read_line_bounded(&mut reader, &mut line) {
            Ok(true) => {}
            Ok(false) | Err(_) => break,
        }
        if let Some(reply) = handle_line(&String::from_utf8_lossy(&line), &token) {
            let _ = writeln!(stdout, "{reply}");
            let _ = stdout.flush();
        }
    }
}

fn read_line_bounded(reader: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<bool> {
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(!line.is_empty());
        }
        let end = available
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(available.len(), |index| index + 1);
        if line.len() + end > MAX_LINE_BYTES {
            return Err(io::Error::other("MCP request exceeds 64 KiB"));
        }
        let complete = available[end - 1] == b'\n';
        line.extend_from_slice(&available[..end]);
        reader.consume(end);
        if complete {
            return Ok(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn stdio_line_reader_accepts_bounded_input_and_rejects_oversized_lines() {
        let mut input = Cursor::new(b"{}\n".to_vec());
        let mut line = Vec::new();
        assert!(read_line_bounded(&mut input, &mut line).unwrap());
        assert_eq!(line, b"{}\n");

        let mut input = Cursor::new(vec![b'x'; MAX_LINE_BYTES + 1]);
        assert!(read_line_bounded(&mut input, &mut Vec::new()).is_err());
    }
}
