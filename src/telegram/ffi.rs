use std::ffi::c_char;

extern "C" {
    pub fn td_create_client_id() -> i32;
    pub fn td_send(client_id: i32, request: *const c_char);
    pub fn td_receive(timeout: f64) -> *const c_char;
    #[allow(dead_code)]
    pub fn td_execute(request: *const c_char) -> *const c_char;
}
