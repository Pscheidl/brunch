use crate::{ApiError, ApiResult, AppState, auth};
use axum::{
    Json, Router,
    body::{Bytes, to_bytes},
    extract::{Path, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{GenericImageView, ImageEncoder, ImageFormat};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::{Seek, Write},
    process::{Command, Stdio},
};
use tokio::sync::Semaphore;
use uuid::Uuid;

const MAX_SOURCE: usize = 80 * 1024 * 1024;
const MAX_ENCODED: usize = MAX_SOURCE.div_ceil(3) * 4;
const MAX_OUTPUT: usize = 8 * 1024 * 1024;
const DISPLAY_DIMENSION: u32 = 1440;
// The application shares a 640 MiB container with checkout and the mail worker.
static IMAGE_WORKERS: Semaphore = Semaphore::const_new(1);

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/admin/images", post(upload))
        .route("/api/images/{id}", get(read))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImageInput {
    filename: String,
    content_base64: String,
}

struct SanitizedImage {
    content_type: &'static str,
    data: Vec<u8>,
}

/// Enforces the output cap during compression rather than after an unbounded allocation.
#[derive(Default)]
struct BoundedOutput(Vec<u8>);

impl Write for BoundedOutput {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > MAX_OUTPUT.saturating_sub(self.0.len()) {
            return Err(std::io::Error::other(
                "Encoded image exceeds the output limit",
            ));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn processing_error(error: std::io::Error) -> ApiError {
    tracing::error!(%error, "Image thumbnail processor failed");
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Obrázek se nepodařilo zpracovat.",
    )
}

fn sanitize_image(source: Bytes) -> ApiResult<SanitizedImage> {
    if source.is_empty() || source.len() > MAX_SOURCE {
        return Err(ApiError::bad_request("Obrázek smí mít nejvýše 80 MiB."));
    }
    let format = image::guess_format(&source)
        .map_err(|_| ApiError::bad_request("Vyberte skutečný obrázek JPEG, PNG nebo WebP."))?;
    if !matches!(
        format,
        ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP
    ) {
        return Err(ApiError::bad_request(
            "Podporovány jsou pouze obrázky JPEG, PNG a WebP.",
        ));
    }
    // A seekable, automatically unlinked input lets libvips shrink while decoding.
    // Release the compressed upload before starting the native image processor.
    let mut input = tempfile::tempfile().map_err(processing_error)?;
    input.write_all(&source).map_err(processing_error)?;
    drop(source);
    input.rewind().map_err(processing_error)?;
    let thumbnail = Command::new("vips")
        .args([
            "thumbnail",
            "/dev/stdin",
            ".png[strip,bitdepth=8,compression=1]",
            &DISPLAY_DIMENSION.to_string(),
            "--size=down",
            "--fail-on=error",
            "--vips-concurrency=1",
            "--vips-cache-max=0",
        ])
        .stdin(input)
        .stderr(Stdio::null())
        .output()
        .map_err(processing_error)?;
    if !thumbnail.status.success() {
        return Err(ApiError::bad_request(
            "Obrázek nelze načíst. Zvolte jiný soubor.",
        ));
    }
    // Only the small, oriented thumbnail is materialized in the server process.
    let decoded = image::load_from_memory_with_format(&thumbnail.stdout, ImageFormat::Png)
        .map_err(|error| processing_error(std::io::Error::other(error)))?;
    let (width, height) = (decoded.width(), decoded.height());
    let mut output = BoundedOutput::default();
    let content_type;
    let has_transparency =
        decoded.color().has_alpha() && decoded.pixels().any(|(_, _, p)| p[3] < 255);
    let encoded = if has_transparency {
        content_type = "image/png";
        image::codecs::png::PngEncoder::new(&mut output).write_image(
            decoded.into_rgba8().as_raw(),
            width,
            height,
            image::ColorType::Rgba8.into(),
        )
    } else {
        content_type = "image/jpeg";
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut output, 88)
            .encode_image(&decoded.into_rgb8())
    };
    encoded.map_err(|_| {
        ApiError::bad_request("Obrázek je po úpravě příliš velký. Zmenšete jeho rozměry.")
    })?;
    Ok(SanitizedImage {
        content_type,
        data: output.0,
    })
}

fn legacy_json_image(body: Bytes) -> ApiResult<Bytes> {
    let input: ImageInput = serde_json::from_slice(&body)
        .map_err(|_| ApiError::bad_request("Neplatné údaje o obrázku."))?;
    drop(body);
    if input.filename.trim().is_empty()
        || input.filename.chars().count() > 200
        || input.filename.chars().any(char::is_control)
    {
        return Err(ApiError::bad_request("Neplatný název obrázku."));
    }
    if input.content_base64.len() > MAX_ENCODED {
        return Err(ApiError::bad_request("Obrázek smí mít nejvýše 80 MiB."));
    }
    STANDARD
        .decode(input.content_base64)
        .map(Bytes::from)
        .map_err(|_| ApiError::bad_request("Neplatná data obrázku."))
}

async fn upload(State(state): State<AppState>, request: Request) -> ApiResult<Json<Value>> {
    let admin = auth::require_admin(&state, request.headers()).await?;
    // Authenticate and acquire the worker before buffering any part of a large upload.
    let binary = request
        .headers()
        .get(header::CONTENT_TYPE)
        .is_some_and(|value| value == "application/octet-stream");
    let permit = IMAGE_WORKERS
        .acquire()
        .await
        .expect("static semaphore is never closed");
    let limit = if binary {
        MAX_SOURCE
    } else {
        MAX_ENCODED + 4096
    };
    let body = to_bytes(request.into_body(), limit).await.map_err(|_| {
        ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "Obrázek smí mít nejvýše 80 MiB.",
        )
    })?;
    let sanitized = tokio::task::spawn_blocking(move || {
        // Retain the processing permit even if the HTTP request is disconnected.
        let _permit = permit;
        let source = if binary {
            body
        } else {
            legacy_json_image(body)?
        };
        sanitize_image(source)
    })
    .await
    .map_err(|_| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Obrázek se nepodařilo zpracovat.",
        )
    })??;
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO images(id,content_type,data,created_by) VALUES ($1,$2,$3,$4)")
        .bind(id)
        .bind(sanitized.content_type)
        .bind(sanitized.data)
        .bind(admin.id)
        .execute(&state.pool)
        .await?;
    Ok(Json(json!({"url":format!("/api/images/{id}")})))
}

async fn read(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> ApiResult<Response> {
    let (content_type, data): (String, Vec<u8>) =
        sqlx::query_as("SELECT content_type,data FROM images WHERE id=$1")
            .bind(id)
            .fetch_optional(&state.pool)
            .await?
            .ok_or_else(|| ApiError::not_found("Obrázek neexistuje."))?;
    let etag = format!("\"{id}\"");
    let unchanged = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value == etag);
    let mut response = if unchanged {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        data.into_response()
    };
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&content_type).map_err(|_| {
            ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Obrázek není dostupný.")
        })?,
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    headers.insert(
        header::ETAG,
        HeaderValue::from_str(&etag).expect("UUID ETag"),
    );
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_phone_photo_is_resized_compressed_and_oriented() {
        let rgb = image::RgbImage::from_pixel(4800, 1200, image::Rgb([81, 144, 62]));
        let mut source = Vec::new();
        let mut encoder = image::codecs::jpeg::JpegEncoder::new(&mut source);
        encoder
            .set_exif_metadata(
                b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec(),
            )
            .unwrap();
        encoder.encode_image(&rgb).unwrap();
        source.resize(MAX_SOURCE, 0);
        let result = sanitize_image(Bytes::from(source)).unwrap();
        assert_eq!(result.content_type, "image/jpeg");
        assert!(result.data.len() < 100_000);
        let img = image::load_from_memory(&result.data).unwrap();
        assert_eq!(img.dimensions(), (360, 1440));
        assert!(!result.data.windows(6).any(|part| part == b"Exif\0\0"));
        assert!(sanitize_image(Bytes::from(vec![0; MAX_SOURCE + 1])).is_err());
    }
}
