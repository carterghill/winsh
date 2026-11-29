use std::{fs::File, io, os::windows::io::AsRawHandle};
use windows_sys::Win32::{
    Foundation::{ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED},
    Storage::FileSystem::*,
};
#[allow(unsafe_code)]
pub(crate) fn file_id(
    file: &File,
    legacy: &winapi_util::file::Information,
) -> io::Result<(u64, u128)> {
    // ReFS file identifiers are 128 bits. Truncating them could alias two
    // different files while rebuilding a hard-link group.
    let mut info = FILE_ID_INFO::default();
    // SAFETY: the live handle and sized output match the FileIdInfo class.
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            (&raw mut info).cast(),
            size_of_val(&info) as u32,
        )
    } != 0
    {
        return Ok((
            info.VolumeSerialNumber,
            u128::from_le_bytes(info.FileId.Identifier),
        ));
    }
    let error = io::Error::last_os_error();
    if matches!(
        error.raw_os_error().map(|e| e as u32),
        Some(ERROR_INVALID_FUNCTION | ERROR_NOT_SUPPORTED | ERROR_INVALID_PARAMETER)
    ) {
        Ok((legacy.volume_serial_number(), legacy.file_index().into()))
    } else {
        Err(error)
    }
}
/// Query allocation on the open entry, including sparse or compressed data.
#[allow(unsafe_code)]
pub(crate) fn allocation(file: &File, attributes: u32) -> io::Result<u64> {
    if attributes & (FILE_ATTRIBUTE_COMPRESSED | FILE_ATTRIBUTE_SPARSE_FILE) != 0 {
        let mut info = FILE_COMPRESSION_INFO::default();
        // SAFETY: the output structure and size correspond to FileCompressionInfo.
        if unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileCompressionInfo,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        return info.CompressedFileSize.try_into().map_err(io::Error::other);
    }
    let mut info = FILE_STANDARD_INFO::default();
    // SAFETY: the output structure and size correspond to FileStandardInfo.
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileStandardInfo,
            (&raw mut info).cast(),
            size_of_val(&info) as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    info.AllocationSize.try_into().map_err(io::Error::other)
}
