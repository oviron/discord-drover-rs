use core::ffi::c_void;
use core::sync::atomic::{AtomicPtr, Ordering};
use std::path::Path;

use drover_common::options::{DLL_FILENAME, PHOENIX_DLL_FILENAME};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

unsafe extern "system" fn default_stub() -> i32 {
    0x80004005u32 as i32 // E_FAIL
}

macro_rules! define_forwards {
    ($(($slot:ident, $name:ident, $c_name:literal)),* $(,)?) => {
        $(
            static $slot: AtomicPtr<c_void> = AtomicPtr::new(default_stub as *mut c_void);

            #[cfg(target_arch = "x86_64")]
            /// # Safety
            /// Forwarding stub to the original system DLL export.
            #[unsafe(no_mangle)]
            #[unsafe(naked)]
            pub unsafe extern "C" fn $name() {
                core::arch::naked_asm!(
                    "jmp qword ptr [rip + {ptr}]",
                    ptr = sym $slot,
                );
            }

            #[cfg(target_arch = "x86")]
            /// # Safety
            /// Forwarding stub to the original system DLL export.
            #[unsafe(no_mangle)]
            #[unsafe(naked)]
            pub unsafe extern "C" fn $name() {
                core::arch::naked_asm!(
                    "jmp dword ptr [{ptr}]",
                    ptr = sym $slot,
                );
            }
        )*
    };
}

macro_rules! resolve_forwards {
    ($module:expr, $(($slot:ident, $c_name:literal)),* $(,)?) => {
        $(
            if let Some(proc) = GetProcAddress($module, $c_name.as_ptr().cast::<u8>()) {
                $slot.store(proc as *mut c_void, Ordering::Release);
            }
        )*
    };
}

define_forwards!(
    // version.dll (1..17)
    (REAL_GET_FILE_VERSION_INFO_A, GetFileVersionInfoA, c"GetFileVersionInfoA"),
    (REAL_GET_FILE_VERSION_INFO_BY_HANDLE, GetFileVersionInfoByHandle, c"GetFileVersionInfoByHandle"),
    (REAL_GET_FILE_VERSION_INFO_EX_A, GetFileVersionInfoExA, c"GetFileVersionInfoExA"),
    (REAL_GET_FILE_VERSION_INFO_EX_W, GetFileVersionInfoExW, c"GetFileVersionInfoExW"),
    (REAL_GET_FILE_VERSION_INFO_SIZE_A, GetFileVersionInfoSizeA, c"GetFileVersionInfoSizeA"),
    (REAL_GET_FILE_VERSION_INFO_SIZE_EX_A, GetFileVersionInfoSizeExA, c"GetFileVersionInfoSizeExA"),
    (REAL_GET_FILE_VERSION_INFO_SIZE_EX_W, GetFileVersionInfoSizeExW, c"GetFileVersionInfoSizeExW"),
    (REAL_GET_FILE_VERSION_INFO_SIZE_W, GetFileVersionInfoSizeW, c"GetFileVersionInfoSizeW"),
    (REAL_GET_FILE_VERSION_INFO_W, GetFileVersionInfoW, c"GetFileVersionInfoW"),
    (REAL_VER_FIND_FILE_A, VerFindFileA, c"VerFindFileA"),
    (REAL_VER_FIND_FILE_W, VerFindFileW, c"VerFindFileW"),
    (REAL_VER_INSTALL_FILE_A, VerInstallFileA, c"VerInstallFileA"),
    (REAL_VER_INSTALL_FILE_W, VerInstallFileW, c"VerInstallFileW"),
    (REAL_VER_LANGUAGE_NAME_A, VerLanguageNameA, c"VerLanguageNameA"),
    (REAL_VER_LANGUAGE_NAME_W, VerLanguageNameW, c"VerLanguageNameW"),
    (REAL_VER_QUERY_VALUE_A, VerQueryValueA, c"VerQueryValueA"),
    (REAL_VER_QUERY_VALUE_W, VerQueryValueW, c"VerQueryValueW"),
    // CoreMessaging.dll (18..48)
    (REAL_CORE_UI_CALL_COMPUTE_MAXIMUM_MESSAGE_SIZE, CoreUICallComputeMaximumMessageSize, c"CoreUICallComputeMaximumMessageSize"),
    (REAL_CORE_UI_CALL_CREATE_CONVERSATION_HOST, CoreUICallCreateConversationHost, c"CoreUICallCreateConversationHost"),
    (REAL_CORE_UI_CALL_CREATE_ENDPOINT_HOST, CoreUICallCreateEndpointHost, c"CoreUICallCreateEndpointHost"),
    (REAL_CORE_UI_CALL_CREATE_ENDPOINT_HOST_WITH_SEND_PRIORITY, CoreUICallCreateEndpointHostWithSendPriority, c"CoreUICallCreateEndpointHostWithSendPriority"),
    (REAL_CORE_UI_CALL_GET_ADDRESS_OF_PARAMETER_IN_BUFFER, CoreUICallGetAddressOfParameterInBuffer, c"CoreUICallGetAddressOfParameterInBuffer"),
    (REAL_CORE_UI_CALL_RECEIVE, CoreUICallReceive, c"CoreUICallReceive"),
    (REAL_CORE_UI_CALL_SEND, CoreUICallSend, c"CoreUICallSend"),
    (REAL_CORE_UI_CALL_SEND_VA_LIST, CoreUICallSendVaList, c"CoreUICallSendVaList"),
    (REAL_CORE_UI_CONFIGURE_TEST_HOST, CoreUIConfigureTestHost, c"CoreUIConfigureTestHost"),
    (REAL_CORE_UI_CONFIGURE_USER_INTEGRATION, CoreUIConfigureUserIntegration, c"CoreUIConfigureUserIntegration"),
    (REAL_CORE_UI_CREATE, CoreUICreate, c"CoreUICreate"),
    (REAL_CORE_UI_CREATE_ANONYMOUS_STREAM, CoreUICreateAnonymousStream, c"CoreUICreateAnonymousStream"),
    (REAL_CORE_UI_CREATE_EX, CoreUICreateEx, c"CoreUICreateEx"),
    (REAL_CORE_UI_INITIALIZE_TEST_SERVICE, CoreUIInitializeTestService, c"CoreUIInitializeTestService"),
    (REAL_CORE_UI_OPEN_EXISTING, CoreUIOpenExisting, c"CoreUIOpenExisting"),
    (REAL_CORE_UI_ROUTE_TO_TEST_REGISTRAR, CoreUIRouteToTestRegistrar, c"CoreUIRouteToTestRegistrar"),
    (REAL_CORE_UI_UNINITIALIZE_TEST_SERVICE, CoreUIUninitializeTestService, c"CoreUIUninitializeTestService"),
    (REAL_CREATE_DISPATCHER_QUEUE_CONTROLLER, CreateDispatcherQueueController, c"CreateDispatcherQueueController"),
    (REAL_CREATE_DISPATCHER_QUEUE_FOR_CURRENT_THREAD, CreateDispatcherQueueForCurrentThread, c"CreateDispatcherQueueForCurrentThread"),
    (REAL_DLL_CAN_UNLOAD_NOW, DllCanUnloadNow, c"DllCanUnloadNow"),
    (REAL_DLL_GET_ACTIVATION_FACTORY, DllGetActivationFactory, c"DllGetActivationFactory"),
    (REAL_DLL_GET_CLASS_OBJECT, DllGetClassObject, c"DllGetClassObject"),
    (REAL_GET_DISPATCHER_QUEUE_FOR_CURRENT_THREAD, GetDispatcherQueueForCurrentThread, c"GetDispatcherQueueForCurrentThread"),
    (REAL_MSG_BLOB_CREATE_SHARED, MsgBlobCreateShared, c"MsgBlobCreateShared"),
    (REAL_MSG_BLOB_CREATE_STACK, MsgBlobCreateStack, c"MsgBlobCreateStack"),
    (REAL_MSG_BUFFER_SHARE, MsgBufferShare, c"MsgBufferShare"),
    (REAL_MSG_RELEASE, MsgRelease, c"MsgRelease"),
    (REAL_MSG_STRING_CREATE_SHARED, MsgStringCreateShared, c"MsgStringCreateShared"),
    (REAL_MSG_STRING_CREATE_STACK, MsgStringCreateStack, c"MsgStringCreateStack"),
    (REAL_SERVICE_MAIN, ServiceMain, c"ServiceMain"),
    (REAL_SVCHOST_PUSH_SERVICE_GLOBALS, SvchostPushServiceGlobals, c"SvchostPushServiceGlobals"),
);

fn system32_dir() -> Option<String> {
    let mut buf = [0u16; 260];
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..len]))
}

pub unsafe fn load_original_system_dll(current_module_path: &Path) {
    let Some(sys_dir) = system32_dir() else {
        return;
    };

    let is_phoenix_dll = current_module_path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case(PHOENIX_DLL_FILENAME));

    let dll_name = if is_phoenix_dll {
        PHOENIX_DLL_FILENAME
    } else {
        DLL_FILENAME
    };

    let full_path = format!("{}\\{}", sys_dir.trim_end_matches('\\'), dll_name);
    let wide: Vec<u16> = full_path.encode_utf16().chain(core::iter::once(0)).collect();
    let h_original = unsafe { LoadLibraryW(wide.as_ptr()) };
    if h_original.is_null() {
        return;
    }

    unsafe {
        if is_phoenix_dll {
            resolve_forwards!(
                h_original,
                (REAL_CORE_UI_CALL_COMPUTE_MAXIMUM_MESSAGE_SIZE, c"CoreUICallComputeMaximumMessageSize"),
                (REAL_CORE_UI_CALL_CREATE_CONVERSATION_HOST, c"CoreUICallCreateConversationHost"),
                (REAL_CORE_UI_CALL_CREATE_ENDPOINT_HOST, c"CoreUICallCreateEndpointHost"),
                (REAL_CORE_UI_CALL_CREATE_ENDPOINT_HOST_WITH_SEND_PRIORITY, c"CoreUICallCreateEndpointHostWithSendPriority"),
                (REAL_CORE_UI_CALL_GET_ADDRESS_OF_PARAMETER_IN_BUFFER, c"CoreUICallGetAddressOfParameterInBuffer"),
                (REAL_CORE_UI_CALL_RECEIVE, c"CoreUICallReceive"),
                (REAL_CORE_UI_CALL_SEND, c"CoreUICallSend"),
                (REAL_CORE_UI_CALL_SEND_VA_LIST, c"CoreUICallSendVaList"),
                (REAL_CORE_UI_CONFIGURE_TEST_HOST, c"CoreUIConfigureTestHost"),
                (REAL_CORE_UI_CONFIGURE_USER_INTEGRATION, c"CoreUIConfigureUserIntegration"),
                (REAL_CORE_UI_CREATE, c"CoreUICreate"),
                (REAL_CORE_UI_CREATE_ANONYMOUS_STREAM, c"CoreUICreateAnonymousStream"),
                (REAL_CORE_UI_CREATE_EX, c"CoreUICreateEx"),
                (REAL_CORE_UI_INITIALIZE_TEST_SERVICE, c"CoreUIInitializeTestService"),
                (REAL_CORE_UI_OPEN_EXISTING, c"CoreUIOpenExisting"),
                (REAL_CORE_UI_ROUTE_TO_TEST_REGISTRAR, c"CoreUIRouteToTestRegistrar"),
                (REAL_CORE_UI_UNINITIALIZE_TEST_SERVICE, c"CoreUIUninitializeTestService"),
                (REAL_CREATE_DISPATCHER_QUEUE_CONTROLLER, c"CreateDispatcherQueueController"),
                (REAL_CREATE_DISPATCHER_QUEUE_FOR_CURRENT_THREAD, c"CreateDispatcherQueueForCurrentThread"),
                (REAL_DLL_CAN_UNLOAD_NOW, c"DllCanUnloadNow"),
                (REAL_DLL_GET_ACTIVATION_FACTORY, c"DllGetActivationFactory"),
                (REAL_DLL_GET_CLASS_OBJECT, c"DllGetClassObject"),
                (REAL_GET_DISPATCHER_QUEUE_FOR_CURRENT_THREAD, c"GetDispatcherQueueForCurrentThread"),
                (REAL_MSG_BLOB_CREATE_SHARED, c"MsgBlobCreateShared"),
                (REAL_MSG_BLOB_CREATE_STACK, c"MsgBlobCreateStack"),
                (REAL_MSG_BUFFER_SHARE, c"MsgBufferShare"),
                (REAL_MSG_RELEASE, c"MsgRelease"),
                (REAL_MSG_STRING_CREATE_SHARED, c"MsgStringCreateShared"),
                (REAL_MSG_STRING_CREATE_STACK, c"MsgStringCreateStack"),
                (REAL_SERVICE_MAIN, c"ServiceMain"),
                (REAL_SVCHOST_PUSH_SERVICE_GLOBALS, c"SvchostPushServiceGlobals"),
            );
        } else {
            resolve_forwards!(
                h_original,
                (REAL_GET_FILE_VERSION_INFO_A, c"GetFileVersionInfoA"),
                (REAL_GET_FILE_VERSION_INFO_BY_HANDLE, c"GetFileVersionInfoByHandle"),
                (REAL_GET_FILE_VERSION_INFO_EX_A, c"GetFileVersionInfoExA"),
                (REAL_GET_FILE_VERSION_INFO_EX_W, c"GetFileVersionInfoExW"),
                (REAL_GET_FILE_VERSION_INFO_SIZE_A, c"GetFileVersionInfoSizeA"),
                (REAL_GET_FILE_VERSION_INFO_SIZE_EX_A, c"GetFileVersionInfoSizeExA"),
                (REAL_GET_FILE_VERSION_INFO_SIZE_EX_W, c"GetFileVersionInfoSizeExW"),
                (REAL_GET_FILE_VERSION_INFO_SIZE_W, c"GetFileVersionInfoSizeW"),
                (REAL_GET_FILE_VERSION_INFO_W, c"GetFileVersionInfoW"),
                (REAL_VER_FIND_FILE_A, c"VerFindFileA"),
                (REAL_VER_FIND_FILE_W, c"VerFindFileW"),
                (REAL_VER_INSTALL_FILE_A, c"VerInstallFileA"),
                (REAL_VER_INSTALL_FILE_W, c"VerInstallFileW"),
                (REAL_VER_LANGUAGE_NAME_A, c"VerLanguageNameA"),
                (REAL_VER_LANGUAGE_NAME_W, c"VerLanguageNameW"),
                (REAL_VER_QUERY_VALUE_A, c"VerQueryValueA"),
                (REAL_VER_QUERY_VALUE_W, c"VerQueryValueW"),
            );
        }
    }
}
