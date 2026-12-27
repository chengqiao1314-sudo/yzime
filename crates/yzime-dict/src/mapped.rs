//! 只读文件映射（Windows）。

use std::io;
use std::path::Path;

use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, GetFileSizeEx, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, OPEN_EXISTING,
};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_READ, PAGE_READONLY,
};

pub struct MappedFile {
    ptr: *const u8,
    len: usize,
    mapping: HANDLE,
    file: HANDLE,
}

// 映射区只读且在整个生命周期内有效
unsafe impl Send for MappedFile {}
unsafe impl Sync for MappedFile {}

impl MappedFile {
    pub fn open(path: &Path) -> io::Result<Self> {
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            let file = CreateFileW(
                wide.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | windows_sys::Win32::Storage::FileSystem::FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            );
            if file == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let mut size: i64 = 0;
            if GetFileSizeEx(file, &mut size) == 0 {
                let err = io::Error::last_os_error();
                CloseHandle(file);
                return Err(err);
            }
            if size <= 0 {
                CloseHandle(file);
                return Err(io::Error::new(io::ErrorKind::InvalidData, "空文件"));
            }
            let mapping = CreateFileMappingW(file, std::ptr::null(), PAGE_READONLY, 0, 0, std::ptr::null());
            if mapping.is_null() {
                let err = io::Error::last_os_error();
                CloseHandle(file);
                return Err(err);
            }
            let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
            let ptr = view.Value as *const u8;
            if ptr.is_null() {
                let err = io::Error::last_os_error();
                CloseHandle(mapping);
                CloseHandle(file);
                return Err(err);
            }
            Ok(Self {
                ptr,
                len: size as usize,
                mapping,
                file,
            })
        }
    }

    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl Drop for MappedFile {
    fn drop(&mut self) {
        unsafe {
            if !self.ptr.is_null() {
                let view = windows_sys::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS {
                    Value: self.ptr as *mut std::ffi::c_void,
                };
                UnmapViewOfFile(view);
            }
            if !self.mapping.is_null() {
                CloseHandle(self.mapping);
            }
            if self.file != INVALID_HANDLE_VALUE {
                CloseHandle(self.file);
            }
        }
    }
}

use std::os::windows::ffi::OsStrExt;
