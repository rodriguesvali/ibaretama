use std::io::Cursor;

use ibaretama::catalog::{
    adapters::outbound::local_image_storage::LocalImageStorage,
    application::image_storage::{ImageStorage, ImageVariant, MAX_IMAGE_UPLOAD_BYTES},
    domain::CatalogError,
};
use image::{DynamicImage, ImageFormat, RgbImage};
use uuid::Uuid;

fn make_temp_storage() -> (std::path::PathBuf, LocalImageStorage) {
    let dir = std::env::temp_dir().join(format!("ibaretama-img-test-{}", Uuid::new_v4()));
    let storage = LocalImageStorage::new(dir.clone());
    (dir, storage)
}

fn encode_test_image(width: u32, height: u32, format: ImageFormat) -> Vec<u8> {
    let img = DynamicImage::ImageRgb8(RgbImage::from_fn(width, height, |x, y| {
        image::Rgb([(x % 255) as u8, (y % 255) as u8, 120])
    }));
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, format).expect("encode test image");
    buf.into_inner()
}

/// Inserts a synthetic JPEG APP1 EXIF segment containing a private marker string
/// right after the SOI (`FF D8`) header so we can verify complete EXIF stripping.
fn inject_fake_exif_into_jpeg(jpeg: &[u8], secret_marker: &[u8]) -> Vec<u8> {
    assert!(jpeg.len() >= 2 && jpeg[0] == 0xFF && jpeg[1] == 0xD8);
    let mut payload = b"Exif\0\0".to_vec();
    payload.extend_from_slice(secret_marker);
    let seg_len = u16::try_from(payload.len() + 2).unwrap();

    let mut out = Vec::with_capacity(jpeg.len() + payload.len() + 4);
    out.extend_from_slice(&jpeg[..2]);
    out.extend_from_slice(&[0xFF, 0xE1]); // APP1
    out.extend_from_slice(&seg_len.to_be_bytes());
    out.extend_from_slice(&payload);
    out.extend_from_slice(&jpeg[2..]);
    out
}

/// Builds a tiny syntactically valid PNG IHDR chunk advertising dimensions > 50 MP
/// without allocating huge buffers, verifying the decoder rejects > 50 MP before pixel decode.
fn make_oversized_header_png(width: u32, height: u32) -> Vec<u8> {
    let mut png = Vec::new();
    // PNG signature
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    // IHDR length = 13
    png.extend_from_slice(&13u32.to_be_bytes());
    let mut ihdr = Vec::with_capacity(17);
    ihdr.extend_from_slice(b"IHDR");
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit RGB
    png.extend_from_slice(&ihdr);
    // CRC32 over IHDR type+data
    let crc = crc32(&ihdr);
    png.extend_from_slice(&crc.to_be_bytes());
    // Minimal IEND
    png.extend_from_slice(&0u32.to_be_bytes());
    png.extend_from_slice(b"IEND");
    png.extend_from_slice(&0xAE42_6082u32.to_be_bytes());
    png
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

#[tokio::test]
async fn generates_webp_variants_without_upscaling_and_strips_exif() {
    let (dir, storage) = make_temp_storage();

    // 1. Large landscape JPEG with synthetic EXIF GPS marker (2000x1000)
    let raw_jpeg = encode_test_image(2000, 1000, ImageFormat::Jpeg);
    let gps_marker = b"PRIVATE_GPS_IBARETAMA_23_55S_46_63W";
    let jpeg_with_exif = inject_fake_exif_into_jpeg(&raw_jpeg, gps_marker);
    assert!(
        jpeg_with_exif
            .windows(gps_marker.len())
            .any(|w| w == gps_marker)
    );

    let stored = storage
        .process_and_store(jpeg_with_exif)
        .await
        .expect("large JPEG should process cleanly");
    assert_eq!(stored.width_px, 1600);
    assert_eq!(stored.height_px, 800);

    for (variant, expected_w, expected_h) in [
        (ImageVariant::Small300, 300, 150),
        (ImageVariant::Medium800, 800, 400),
        (ImageVariant::Large1600, 1600, 800),
    ] {
        let bytes = storage
            .load_variant(stored.storage_key, variant)
            .await
            .expect("read variant")
            .expect("variant file exists");
        // Verify RIFF....WEBP magic bytes
        assert!(bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP");
        // Verify zero EXIF/GPS leak
        assert!(
            !bytes.windows(gps_marker.len()).any(|w| w == gps_marker),
            "EXIF marker leaked into WebP variant"
        );
        let decoded = image::load_from_memory(&bytes).expect("decode WebP variant");
        assert_eq!(
            (decoded.width(), decoded.height()),
            (expected_w, expected_h)
        );
    }

    // 2. Small PNG (200x100) must NOT be upscaled
    let small_png = encode_test_image(200, 100, ImageFormat::Png);
    let small_stored = storage
        .process_and_store(small_png)
        .await
        .expect("small PNG should process");
    assert_eq!(small_stored.width_px, 200);
    assert_eq!(small_stored.height_px, 100);

    for variant in ImageVariant::ALL {
        let bytes = storage
            .load_variant(small_stored.storage_key, variant)
            .await
            .unwrap()
            .unwrap();
        let decoded = image::load_from_memory(&bytes).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (200, 100));
    }

    // 3. Deletion removes variants cleanly and is idempotent
    storage.delete(stored.storage_key).await.unwrap();
    assert!(
        storage
            .load_variant(stored.storage_key, ImageVariant::Medium800)
            .await
            .unwrap()
            .is_none()
    );
    storage.delete(stored.storage_key).await.unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn rejects_invalid_magic_bytes_oversized_payload_and_exceeding_50mp() {
    let (dir, storage) = make_temp_storage();

    // 1. Text/SVG disguised as .jpg -> rejected by magic bytes
    let fake_jpg =
        b"<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>".to_vec();
    let err = storage
        .process_and_store(fake_jpg)
        .await
        .expect_err("non-image magic bytes must be rejected");
    assert!(matches!(err, CatalogError::InvalidInput(_)));

    // 2. Empty payload -> rejected
    let err = storage
        .process_and_store(Vec::new())
        .await
        .expect_err("empty payload must be rejected");
    assert!(matches!(err, CatalogError::InvalidInput(_)));

    // 3. Payload > 15 MB -> rejected before decode
    let too_big = vec![0u8; MAX_IMAGE_UPLOAD_BYTES + 1];
    let err = storage
        .process_and_store(too_big)
        .await
        .expect_err("> 15MB payload must be rejected");
    assert!(matches!(err, CatalogError::InvalidInput(_)));

    // 4. Resolution > 50 MP (8000x7000 = 56 MP) -> rejected before pixel allocation
    let huge_dims_png = make_oversized_header_png(8000, 7000);
    let err = storage
        .process_and_store(huge_dims_png)
        .await
        .expect_err("> 50MP image must be rejected");
    assert!(matches!(err, CatalogError::InvalidInput(_)));

    let _ = std::fs::remove_dir_all(&dir);
}
