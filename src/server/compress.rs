use async_compression::tokio::bufread::GzipEncoder;
use rocket::{fairing::AdHoc, http::Header, tokio::io};
use std::io::Cursor;

pub fn fairing() -> AdHoc {
    AdHoc::on_response("Gzip Compression", |req, res| {
        Box::pin(async move {
            // Check if the client accepts gzip encoding.
            if !req
                .headers()
                .get_one("Accept-Encoding")
                .map(|encodings| encodings.split(',').any(|x| x.trim() == "gzip"))
                .unwrap_or(false)
            {
                return;
            }

            // Check if the response is already encoded.
            if res.headers().get_one("Content-Encoding").is_some() {
                return;
            }

            // Encode the response.
            let mut body = res.body_mut().take();
            let mut raw = Vec::new();
            if let Err(err) = io::copy(&mut body, &mut raw).await {
                error!("Failed to read response body for compression: {err}");
                res.set_sized_body(raw.len(), Cursor::new(raw));
                return;
            }

            let mut compressor = GzipEncoder::with_quality(
                io::BufReader::new(Cursor::new(raw.as_slice())),
                async_compression::Level::Best,
            );
            let mut compressed = Vec::new();
            if let Err(err) = io::copy(&mut compressor, &mut compressed).await {
                error!("Failed to compress response body: {err}");
                res.set_sized_body(raw.len(), Cursor::new(raw));
                return;
            }

            // Set the response's body and headers.
            res.set_header(Header::new("Content-Encoding", "gzip"));
            res.set_sized_body(compressed.len(), Cursor::new(compressed));
        })
    })
}
