# Zero-Corruption Metadata Preservation & Privacy Engine

Implemented in `crates/multirar-metadata/src/lib.rs` and enforced inside `crates/multirar-gfn/src/lib.rs`.

## 1. Preserved Metadata Fields
- **Filesystem Identity**: Original filename, original extension, relative directory hierarchy, and explicit directory entries.
- **Full Timestamps (100-ns NTFS Precision)**:
  - `creation_time`, `accessed_time`, and `modified_time` captured in Unix nanoseconds and restored on Windows in a **single atomic Win32 `SetFileTime` call** (`FILE_FLAG_BACKUP_SEMANTICS | FILE_WRITE_ATTRIBUTES`), eliminating partial timestamp clobbering.
- **Windows File Attributes**: `GetFileAttributesW` / `SetFileAttributesW` (`READONLY`, `HIDDEN`, `SYSTEM`, `ARCHIVE`).
- **NTFS Alternate Data Streams (ADS)**: Enumerated via Win32 `FindFirstStreamW` / `FindNextStreamW` (`<= 1 MiB` non-default streams) and restored verbatim on NTFS target volumes.
- **Embedded Image & Document Metadata**:
  - Original image/document bytes inside `.gfn` preserve EXIF/XMP/ICC/OpenXML/PDF metadata bit-for-bit without duplicating raw EXIF/ICC byte blobs inside the archive manifest (`capture_archive_metadata`).
  - Standalone inspection/conversion helpers (`capture_metadata`, `inspect_jpeg_segments`, `inject_jpeg_metadata`) remain available for format conversion workflows.

## 2. Zero-Corruption Windows NTFS Restoration Order
To guarantee **zero metadata corruption** during archive extraction on Windows NTFS:
1. **Pre-Verify Cryptographic Metadata Integrity**: Before writing any file, GFN v2 verifies each entry's canonical `metadata_blake3` digest (`compute_metadata_blake3`) AND verifies the archive-wide Merkle root and `ML-DSA-87` signature.
2. **Clear `READONLY` Attribute Before Updates**: Ensures existing destination files or restored streams never fail with `ACCESS_DENIED`.
3. **Write NTFS Alternate Data Streams FIRST**: Because writing an ADS updates the base file's `LastWriteTime`, ADS streams are always written *before* timestamps are applied.
4. **Apply Atomic Win32 `SetFileTime` SECOND**: Sets `CreationTime`, `LastAccessTime`, and `LastWriteTime` together in one syscall so OS writes cannot overwrite prior timestamps.
5. **Apply `SetFileAttributesW` LAST**: Restores `READONLY`, `HIDDEN`, and `ARCHIVE` flags *after* all stream and timestamp operations complete.
6. **Two-Phase Bottom-Up Directory Restoration**: In `extract_gfn_archive_with_key`, directory metadata (timestamps, ADS, attributes) is deferred until *after* all child files are extracted and restored deepest-path-first so creating child files never clobbers parent directory timestamps.

## 3. Honest Reporting & Privacy Mode
- `restore_metadata()` returns a `MetadataReport` explicitly listing `preserved_fields` and any `unpreserved_fields` (e.g. NTFS ADS on a FAT32/exFAT drive).
- Metadata is preserved by default; an explicit `privacy_strip_metadata` toggle scrubs timestamps, Windows attributes, NTFS ADS, and JPEG EXIF/XMP segments (`strip_jpeg_exif`) only when explicitly requested.
