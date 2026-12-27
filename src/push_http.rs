//! Persistent libcurl HTTP client for keep-alive peer polling and Web Push delivery
//! without spawning `curl` subprocesses.

use std::ffi::{CStr, CString, c_char, c_int, c_long, c_void};
use std::sync::OnceLock;

const CURL_GLOBAL_DEFAULT: c_long = 3;
const CURLE_OK: c_int = 0;
const CURLOPT_WRITEDATA: c_int = 10_001;
const CURLOPT_URL: c_int = 10_002;
const CURLOPT_POSTFIELDS: c_int = 10_015;
const CURLOPT_HTTPHEADER: c_int = 10_023;
const CURLOPT_WRITEFUNCTION: c_int = 20_011;
const CURLOPT_POST: c_int = 47;
const CURLOPT_POSTFIELDSIZE: c_int = 60;
const CURLOPT_HTTPGET: c_int = 80;
const CURLOPT_NOSIGNAL: c_int = 99;
const CURLOPT_TIMEOUT_MS: c_int = 155;
const CURLOPT_CONNECTTIMEOUT_MS: c_int = 156;
const CURLINFO_REQUEST_SIZE: c_int = 0x20_000c;
const CURLINFO_RESPONSE_CODE: c_int = 0x20_0002;
const MAX_BODY: usize = 4 * 1024 * 1024;

// Linux links the runtime library by its soname, so a build needs no libcurl development package.
#[cfg_attr(target_os = "linux", link(name = "libcurl.so.4", modifiers = "+verbatim"))]
#[cfg_attr(not(target_os = "linux"), link(name = "curl"))]
unsafe extern "C" {
    fn curl_global_init(flags: c_long) -> c_int;
    fn curl_easy_init() -> *mut c_void;
    fn curl_easy_setopt(handle: *mut c_void, option: c_int, ...) -> c_int;
    fn curl_easy_perform(handle: *mut c_void) -> c_int;
    fn curl_easy_getinfo(handle: *mut c_void, info: c_int, ...) -> c_int;
    fn curl_easy_strerror(code: c_int) -> *const c_char;
    fn curl_easy_cleanup(handle: *mut c_void);
    fn curl_slist_append(list: *mut c_void, string: *const c_char) -> *mut c_void;
    fn curl_slist_free_all(list: *mut c_void);
}

struct Slist(*mut c_void);

impl Slist {
    fn from_headers(headers: &[&str]) -> Result<Self, String> {
        let mut list = std::ptr::null_mut();
        for &h in headers {
            let c_str = CString::new(h).map_err(|_| "invalid header".to_string())?;
            let next = unsafe { curl_slist_append(list, c_str.as_ptr()) };
            if next.is_null() {
                if !list.is_null() {
                    unsafe { curl_slist_free_all(list) };
                }
                return Err("curl_slist_append failed".into());
            }
            list = next;
        }
        Ok(Self(list))
    }
}

impl Drop for Slist {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { curl_slist_free_all(self.0) };
        }
    }
}

fn curl_error(code: c_int) -> String {
    let ptr = unsafe { curl_easy_strerror(code) };
    if ptr.is_null() {
        format!("curl error {code}")
    } else {
        unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned()
    }
}

unsafe extern "C" fn write_cb(ptr: *const c_char, size: usize, nmemb: usize, userdata: *mut c_void) -> usize {
    let Some(total) = size.checked_mul(nmemb) else {
        return 0;
    };
    if ptr.is_null() || userdata.is_null() {
        return 0;
    }
    let buf = unsafe { &mut *(userdata as *mut Vec<u8>) };
    if buf.len().saturating_add(total) > MAX_BODY {
        return 0;
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), total) };
    buf.extend_from_slice(slice);
    total
}

/// Single-threaded reusable libcurl easy handle (automatically pools DNS/TCP/TLS/HTTP2 connections).
pub struct HttpClient {
    handle: *mut c_void,
}

impl HttpClient {
    pub fn new() -> Option<Self> {
        static INIT: OnceLock<()> = OnceLock::new();
        INIT.get_or_init(|| {
            let _ = unsafe { curl_global_init(CURL_GLOBAL_DEFAULT) };
        });
        let handle = unsafe { curl_easy_init() };
        if handle.is_null() {
            return None;
        }
        unsafe {
            let _ = curl_easy_setopt(handle, CURLOPT_NOSIGNAL, 1 as c_long);
            let _ = curl_easy_setopt(
                handle,
                CURLOPT_WRITEFUNCTION,
                write_cb as unsafe extern "C" fn(*const c_char, usize, usize, *mut c_void) -> usize,
            );
        }
        Some(Self { handle })
    }

    fn perform(&mut self, url: &CStr, timeout_ms: i64, body: &mut Vec<u8>) -> Result<u16, c_int> {
        let rc = unsafe {
            let _ = curl_easy_setopt(self.handle, CURLOPT_URL, url.as_ptr());
            let _ = curl_easy_setopt(self.handle, CURLOPT_TIMEOUT_MS, timeout_ms as c_long);
            let _ = curl_easy_setopt(self.handle, CURLOPT_WRITEDATA, (body as *mut Vec<u8>).cast::<c_void>());
            curl_easy_perform(self.handle)
        };
        if rc != CURLE_OK {
            return Err(rc);
        }
        let mut code: c_long = 0;
        let info_rc = unsafe { curl_easy_getinfo(self.handle, CURLINFO_RESPONSE_CODE, &mut code as *mut c_long) };
        Ok(if info_rc == CURLE_OK {
            u16::try_from(code).unwrap_or(0)
        } else {
            0
        })
    }

    /// Whether any part of the last request went out. If none did, it certainly had no effect.
    pub fn was_sent(&mut self) -> bool {
        let mut size: c_long = 0;
        let rc = unsafe { curl_easy_getinfo(self.handle, CURLINFO_REQUEST_SIZE, &mut size as *mut c_long) };
        rc != CURLE_OK || size > 0
    }

    /// Gives up on a host that cannot be reached sooner than on one that takes its time.
    pub fn connect_within(&mut self, ms: i64) {
        let _ = unsafe { curl_easy_setopt(self.handle, CURLOPT_CONNECTTIMEOUT_MS, ms as c_long) };
    }

    pub fn get(&mut self, url: &str, timeout_ms: i64) -> Option<Vec<u8>> {
        let c_url = CString::new(url).ok()?;
        let mut body: Vec<u8> = Vec::with_capacity(4096);
        let status = self.perform(&c_url, timeout_ms, &mut body).ok()?;
        (200..=299).contains(&status).then_some(body)
    }

    fn reset_post(&mut self) {
        unsafe {
            let _ = curl_easy_setopt(self.handle, CURLOPT_HTTPHEADER, std::ptr::null::<c_void>());
            let _ = curl_easy_setopt(self.handle, CURLOPT_POSTFIELDS, std::ptr::null::<c_void>());
            let _ = curl_easy_setopt(self.handle, CURLOPT_POSTFIELDSIZE, 0 as c_long);
            let _ = curl_easy_setopt(self.handle, CURLOPT_HTTPGET, 1 as c_long);
        }
    }

    pub fn post(&mut self, url: &str, headers: &[&str], body: &[u8], timeout_ms: i64) -> Result<(u16, String), String> {
        let c_url = CString::new(url).map_err(|_| "invalid url".to_string())?;
        let mut all_headers: Vec<&str> = Vec::with_capacity(headers.len() + 1);
        all_headers.extend_from_slice(headers);
        if !headers
            .iter()
            .any(|h| h.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("expect:")))
        {
            // Disable libcurl's automatic Expect: 100-continue handshake on >1 KiB POSTs,
            // which otherwise stalls 1,000 ms against HTTP/1.0 servers like voice-server.py.
            all_headers.push("Expect:");
        }
        let slist = Slist::from_headers(&all_headers)?;
        let mut resp: Vec<u8> = Vec::with_capacity(1024);
        unsafe {
            let _ = curl_easy_setopt(self.handle, CURLOPT_POST, 1 as c_long);
            let _ = curl_easy_setopt(self.handle, CURLOPT_HTTPHEADER, slist.0);
            let _ = curl_easy_setopt(self.handle, CURLOPT_POSTFIELDS, body.as_ptr().cast::<c_void>());
            let _ = curl_easy_setopt(self.handle, CURLOPT_POSTFIELDSIZE, body.len() as c_long);
        }
        let result = self.perform(&c_url, timeout_ms, &mut resp);
        self.reset_post();
        let status = result.map_err(curl_error)?;
        Ok((status, String::from_utf8_lossy(&resp).trim().to_string()))
    }
}

impl Drop for HttpClient {
    fn drop(&mut self) {
        unsafe { curl_easy_cleanup(self.handle) };
    }
}

#[cfg(test)]
#[path = "push_http_tests.rs"]
mod tests;
