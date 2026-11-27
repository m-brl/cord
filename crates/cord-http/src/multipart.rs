//! `multipart/form-data` bodies, for messages with files.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::client::Body;

/// A file to upload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upload {
    pub filename: String,
    pub data: Vec<u8>,
}

/// A body made of a `payload_json` part followed by `files[0]`, `files[1]`, ...
pub(crate) fn message_with_files(payload_json: &[u8], files: &[Upload]) -> Body {
    let boundary = boundary(payload_json, files);
    let mut bytes = Vec::with_capacity(
        payload_json.len() + files.iter().map(|f| f.data.len() + 200).sum::<usize>() + 200,
    );
    part(
        &mut bytes,
        &boundary,
        "Content-Disposition: form-data; name=\"payload_json\"\r\nContent-Type: application/json",
        payload_json,
    );
    for (index, file) in files.iter().enumerate() {
        let head = format!(
            "Content-Disposition: form-data; name=\"files[{index}]\"; filename=\"{}\"\r\nContent-Type: application/octet-stream",
            quoted(&file.filename),
        );
        part(&mut bytes, &boundary, &head, &file.data);
    }
    bytes.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    Body::new(format!("multipart/form-data; boundary={boundary}"), bytes)
}

fn part(out: &mut Vec<u8>, boundary: &str, headers: &str, data: &[u8]) {
    out.extend_from_slice(format!("--{boundary}\r\n{headers}\r\n\r\n").as_bytes());
    out.extend_from_slice(data);
    out.extend_from_slice(b"\r\n");
}

/// A filename safe inside a quoted header value.
fn quoted(name: &str) -> String {
    name.chars()
        .filter(|c| !matches!(c, '\r' | '\n'))
        .flat_map(|c| match c {
            '"' => vec!['%', '2', '2'],
            '\\' => vec!['%', '5', 'C'],
            c => vec![c],
        })
        .collect()
}

/// Unique enough that it cannot appear in the data: time plus a digest of the content.
fn boundary(payload_json: &[u8], files: &[Upload]) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut digest: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |byte: u8| digest = (digest ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    payload_json.iter().copied().for_each(&mut feed);
    for file in files {
        file.data.iter().copied().for_each(&mut feed);
    }
    format!("----cord{nanos:x}{digest:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_payload_then_files() {
        let files = [Upload {
            filename: "a\"b.txt".to_owned(),
            data: b"hello".to_vec(),
        }];
        let body = message_with_files(br#"{"content":"hi"}"#, &files);
        let boundary = body
            .content_type
            .strip_prefix("multipart/form-data; boundary=")
            .unwrap();
        let text = String::from_utf8(body.bytes).unwrap();
        let expected = format!(
            "--{b}\r\nContent-Disposition: form-data; name=\"payload_json\"\r\n\
             Content-Type: application/json\r\n\r\n{{\"content\":\"hi\"}}\r\n\
             --{b}\r\nContent-Disposition: form-data; name=\"files[0]\"; filename=\"a%22b.txt\"\r\n\
             Content-Type: application/octet-stream\r\n\r\nhello\r\n--{b}--\r\n",
            b = boundary
        );
        assert_eq!(text, expected);
    }
}
