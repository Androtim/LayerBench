//! Direct Win64 FFI declarations and dynamic DLL symbol resolution.
#![allow(non_snake_case, non_camel_case_types)]

use std::ffi::c_void;

pub type BOOL = i32;
pub type HRESULT = i32;
pub type HANDLE = *mut c_void;
pub type HMODULE = *mut c_void;
pub type HWND = *mut c_void;
pub type HDC = *mut c_void;
pub type HINSTANCE = *mut c_void;
pub type HICON = *mut c_void;
pub type HCURSOR = *mut c_void;
pub type HBRUSH = *mut c_void;
pub type LRESULT = isize;
pub type WPARAM = usize;
pub type LPARAM = isize;
pub type ATOM = u16;
pub type SOCKET = usize;

pub const TRUE: BOOL = 1;
pub const FALSE: BOOL = 0;
pub const INVALID_HANDLE_VALUE: HANDLE = (-1isize) as HANDLE;
pub const INVALID_SOCKET: SOCKET = usize::MAX;
pub const SOCKET_ERROR: i32 = -1;

pub const PAGE_NOACCESS: u32 = 0x01;
pub const PAGE_READONLY: u32 = 0x02;
pub const PAGE_READWRITE: u32 = 0x04;
pub const PAGE_EXECUTE_READ: u32 = 0x20;
pub const PAGE_EXECUTE_READWRITE: u32 = 0x40;
pub const PAGE_GUARD: u32 = 0x100;
pub const MEM_COMMIT: u32 = 0x1000;
pub const MEM_RESERVE: u32 = 0x2000;
pub const MEM_DECOMMIT: u32 = 0x4000;
pub const MEM_RELEASE: u32 = 0x8000;

pub const EXCEPTION_CONTINUE_EXECUTION: i32 = -1;
pub const EXCEPTION_CONTINUE_SEARCH: i32 = 0;
pub const EXCEPTION_ACCESS_VIOLATION: u32 = 0xC000_0005;
pub const EXCEPTION_GUARD_PAGE: u32 = 0x8000_0001;

pub const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
pub const WAIT_OBJECT_0: u32 = 0;
pub const WAIT_TIMEOUT: u32 = 0x0000_0102;
pub const INFINITE: u32 = 0xFFFF_FFFF;
pub const CREATE_WAITABLE_TIMER_HIGH_RESOLUTION: u32 = 0x0000_0002;
pub const TIMER_ALL_ACCESS: u32 = 0x001F_0003;

pub const GENERIC_READ: u32 = 0x8000_0000;
pub const GENERIC_WRITE: u32 = 0x4000_0000;
pub const FILE_SHARE_READ: u32 = 0x0000_0001;
pub const CREATE_ALWAYS: u32 = 2;
pub const OPEN_EXISTING: u32 = 3;
pub const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;
pub const FILE_ATTRIBUTE_NORMAL: u32 = 0x0000_0080;
pub const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
pub const PIPE_ACCESS_INBOUND: u32 = 0x0000_0001;
pub const ERROR_FILE_NOT_FOUND: u32 = 2;
pub const ERROR_PATH_NOT_FOUND: u32 = 3;
pub const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
pub const ERROR_MOD_NOT_FOUND: u32 = 126;
pub const ERROR_PROC_NOT_FOUND: u32 = 127;
pub const ERROR_TOO_MANY_POSTS: u32 = 298;
pub const ERROR_HANDLE_EOF: u32 = 38;
pub const ERROR_OPERATION_ABORTED: u32 = 995;
pub const ERROR_IO_PENDING: u32 = 997;
pub const ERROR_DEVICE_NOT_CONNECTED: u32 = 1167;
pub const ERROR_TIMEOUT: u32 = 1460;

pub const COINIT_MULTITHREADED: u32 = 0x0;
pub const CLSCTX_ALL: u32 = 23;
pub const RPC_E_CHANGED_MODE: HRESULT = -2147417850; // 0x80010106

pub const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
pub const WS_VISIBLE: u32 = 0x1000_0000;
pub const CW_USEDEFAULT: i32 = -2147483648;
pub const SW_SHOWNOACTIVATE: i32 = 4;
pub const SW_SHOW: i32 = 5;
pub const SW_MINIMIZE: i32 = 6;
pub const SW_RESTORE: i32 = 9;
pub const SWP_NOMOVE: u32 = 0x0002;
pub const SWP_NOZORDER: u32 = 0x0004;
pub const SWP_NOACTIVATE: u32 = 0x0010;
pub const PM_REMOVE: u32 = 0x0001;
pub const CS_OWNDC: u32 = 0x0020;

pub const WM_DESTROY: u32 = 0x0002;
pub const WM_SIZE: u32 = 0x0005;
pub const WM_PAINT: u32 = 0x000F;
pub const WM_CLOSE: u32 = 0x0010;
pub const WM_ERASEBKGND: u32 = 0x0014;
pub const WM_GETMINMAXINFO: u32 = 0x0024;
pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_KEYUP: u32 = 0x0101;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_RBUTTONDOWN: u32 = 0x0204;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_MOUSEWHEEL: u32 = 0x020A;
pub const WM_USER: u32 = 0x0400;

pub const VK_TAB: usize = 0x09;
pub const VK_RETURN: usize = 0x0D;
pub const VK_ESCAPE: usize = 0x1B;
pub const VK_SPACE: usize = 0x20;
pub const VK_LEFT: usize = 0x25;
pub const VK_UP: usize = 0x26;
pub const VK_RIGHT: usize = 0x27;
pub const VK_DOWN: usize = 0x28;
pub const VK_1: usize = 0x31;
pub const VK_2: usize = 0x32;
pub const VK_3: usize = 0x33;
pub const VK_4: usize = 0x34;
pub const VK_Q: usize = 0x51;
pub const VK_E: usize = 0x45;
pub const VK_W: usize = 0x57;
pub const VK_A: usize = 0x41;
pub const VK_S: usize = 0x53;
pub const VK_D: usize = 0x44;
pub const VK_R: usize = 0x52;
pub const VK_F1: usize = 0x70;

pub const XINPUT_GAMEPAD_DPAD_UP: u16 = 0x0001;
pub const XINPUT_GAMEPAD_DPAD_DOWN: u16 = 0x0002;
pub const XINPUT_GAMEPAD_DPAD_LEFT: u16 = 0x0004;
pub const XINPUT_GAMEPAD_DPAD_RIGHT: u16 = 0x0008;
pub const XINPUT_GAMEPAD_BACK: u16 = 0x0020;
pub const XINPUT_GAMEPAD_A: u16 = 0x1000;
pub const XINPUT_GAMEPAD_B: u16 = 0x2000;

pub const SPI_GETWORKAREA: u32 = 0x0030;
pub const SM_CXSCREEN: i32 = 0;
pub const SM_CYSCREEN: i32 = 1;

pub const AF_INET: i32 = 2;
pub const SOCK_STREAM: i32 = 1;
pub const SOCK_DGRAM: i32 = 2;
pub const IPPROTO_TCP: i32 = 6;
pub const IPPROTO_UDP: i32 = 17;
pub const FIONBIO: i32 = 0x8004_667Eu32 as i32;
pub const WSAEWOULDBLOCK: i32 = 10035;
pub const WSAECONNREFUSED: i32 = 10061;
pub const DIB_RGB_COLORS: u32 = 0;
pub const SRCCOPY: u32 = 0x00CC_0020;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct GUID {
    pub Data1: u32,
    pub Data2: u16,
    pub Data3: u16,
    pub Data4: [u8; 8],
}

impl GUID {
    pub const fn from_u128(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> Self {
        Self {
            Data1: d1,
            Data2: d2,
            Data3: d3,
            Data4: d4,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct LUID {
    pub LowPart: u32,
    pub HighPart: i32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct SYSTEM_INFO {
    pub wProcessorArchitecture: u16,
    pub wReserved: u16,
    pub dwPageSize: u32,
    pub lpMinimumApplicationAddress: usize,
    pub lpMaximumApplicationAddress: usize,
    pub dwActiveProcessorMask: usize,
    pub dwNumberOfProcessors: u32,
    pub dwProcessorType: u32,
    pub dwAllocationGranularity: u32,
    pub wProcessorLevel: u16,
    pub wProcessorRevision: u16,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct SRWLOCK {
    pub Ptr: *mut c_void,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct CONDITION_VARIABLE {
    pub Ptr: *mut c_void,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct RUNTIME_FUNCTION {
    pub BeginAddress: u32,
    pub EndAddress: u32,
    pub UnwindInfoAddress: u32,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct MEMORY_BASIC_INFORMATION {
    pub BaseAddress: *mut c_void,
    pub AllocationBase: *mut c_void,
    pub AllocationProtect: u32,
    pub PartitionId: u16,
    pub RegionSize: usize,
    pub State: u32,
    pub Protect: u32,
    pub Type: u32,
}

impl Default for MEMORY_BASIC_INFORMATION {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

#[repr(C)]
pub struct EXCEPTION_RECORD {
    pub ExceptionCode: u32,
    pub ExceptionFlags: u32,
    pub ExceptionRecord: *mut EXCEPTION_RECORD,
    pub ExceptionAddress: *mut c_void,
    pub NumberParameters: u32,
    pub ExceptionInformation: [usize; 15],
}

#[repr(C)]
pub struct EXCEPTION_POINTERS {
    pub ExceptionRecord: *mut EXCEPTION_RECORD,
    pub ContextRecord: *mut c_void,
}

#[repr(C)]
pub struct OVERLAPPED {
    pub Internal: usize,
    pub InternalHigh: usize,
    pub Offset: u32,
    pub OffsetHigh: u32,
    pub hEvent: HANDLE,
}

impl Default for OVERLAPPED {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct FILETIME {
    pub dwLowDateTime: u32,
    pub dwHighDateTime: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct WIN32_FILE_ATTRIBUTE_DATA {
    pub dwFileAttributes: u32,
    pub ftCreationTime: FILETIME,
    pub ftLastAccessTime: FILETIME,
    pub ftLastWriteTime: FILETIME,
    pub nFileSizeHigh: u32,
    pub nFileSizeLow: u32,
}

#[repr(C)]
pub struct WIN32_FIND_DATAW {
    pub dwFileAttributes: u32,
    pub ftCreationTime: FILETIME,
    pub ftLastAccessTime: FILETIME,
    pub ftLastWriteTime: FILETIME,
    pub nFileSizeHigh: u32,
    pub nFileSizeLow: u32,
    pub dwReserved0: u32,
    pub dwReserved1: u32,
    pub cFileName: [u16; 260],
    pub cAlternateFileName: [u16; 14],
}

impl Default for WIN32_FIND_DATAW {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

pub type HMONITOR = *mut c_void;
pub const MONITOR_DEFAULTTONEAREST: u32 = 2;

#[derive(Default)]
#[repr(C)]
pub struct MONITORINFO {
    pub cbSize: u32,
    pub rcMonitor: RECT,
    pub rcWork: RECT,
    pub dwFlags: u32,
}

#[derive(Default)]
#[repr(C)]
pub struct WINDOWINFO {
    pub cbSize: u32,
    pub rcWindow: RECT,
    pub rcClient: RECT,
    pub dwStyle: u32,
    pub dwExStyle: u32,
    pub dwWindowStatus: u32,
    pub cxWindowBorders: u32,
    pub cyWindowBorders: u32,
    pub atomWindowType: ATOM,
    pub wCreatorVersion: u16,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct POINT {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct MINMAXINFO {
    pub ptReserved: POINT,
    pub ptMaxSize: POINT,
    pub ptMaxPosition: POINT,
    pub ptMinTrackSize: POINT,
    pub ptMaxTrackSize: POINT,
}

#[repr(C)]
pub struct MSG {
    pub hwnd: HWND,
    pub message: u32,
    pub wParam: WPARAM,
    pub lParam: LPARAM,
    pub time: u32,
    pub pt: POINT,
}

impl Default for MSG {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

pub type WNDPROC = Option<unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT>;

#[repr(C)]
pub struct WNDCLASSEXW {
    pub cbSize: u32,
    pub style: u32,
    pub lpfnWndProc: WNDPROC,
    pub cbClsExtra: i32,
    pub cbWndExtra: i32,
    pub hInstance: HINSTANCE,
    pub hIcon: HICON,
    pub hCursor: HCURSOR,
    pub hbrBackground: HBRUSH,
    pub lpszMenuName: *const u16,
    pub lpszClassName: *const u16,
    pub hIconSm: HICON,
}

#[repr(C)]
pub struct PAINTSTRUCT {
    pub hdc: HDC,
    pub fErase: BOOL,
    pub rcPaint: RECT,
    pub fRestore: BOOL,
    pub fIncUpdate: BOOL,
    pub rgbReserved: [u8; 32],
}

impl Default for PAINTSTRUCT {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

#[repr(C)]
pub struct BITMAPINFOHEADER {
    pub biSize: u32,
    pub biWidth: i32,
    pub biHeight: i32,
    pub biPlanes: u16,
    pub biBitCount: u16,
    pub biCompression: u32,
    pub biSizeImage: u32,
    pub biXPelsPerMeter: i32,
    pub biYPelsPerMeter: i32,
    pub biClrUsed: u32,
    pub biClrImportant: u32,
}

#[repr(C)]
pub struct BITMAPINFO {
    pub bmiHeader: BITMAPINFOHEADER,
    pub bmiColors: [u32; 1],
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct XINPUT_GAMEPAD {
    pub wButtons: u16,
    pub bLeftTrigger: u8,
    pub bRightTrigger: u8,
    pub sThumbLX: i16,
    pub sThumbLY: i16,
    pub sThumbRX: i16,
    pub sThumbRY: i16,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct XINPUT_STATE {
    pub dwPacketNumber: u32,
    pub Gamepad: XINPUT_GAMEPAD,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct XINPUT_VIBRATION {
    pub wLeftMotorSpeed: u16,
    pub wRightMotorSpeed: u16,
}

#[repr(C)]
pub struct FD_SET {
    pub fd_count: u32,
    pub fd_array: [SOCKET; 64],
}

impl Default for FD_SET {
    fn default() -> Self {
        Self {
            fd_count: 0,
            fd_array: [0; 64],
        }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct TIMEVAL {
    pub tv_sec: i32,
    pub tv_usec: i32,
}

#[repr(C)]
pub struct WSADATA {
    pub wVersion: u16,
    pub wHighVersion: u16,
    pub iMaxSockets: u16,
    pub iMaxUdpDg: u16,
    pub lpVendorInfo: *mut i8,
    pub szDescription: [i8; 257],
    pub szSystemStatus: [i8; 129],
}

impl Default for WSADATA {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct SOCKADDR_IN {
    pub sin_family: u16,
    pub sin_port: u16,
    pub sin_addr: u32,
    pub sin_zero: [u8; 8],
}

#[repr(C, packed)]
pub struct WAVEFORMATEX {
    pub wFormatTag: u16,
    pub nChannels: u16,
    pub nSamplesPerSec: u32,
    pub nAvgBytesPerSec: u32,
    pub nBlockAlign: u16,
    pub wBitsPerSample: u16,
    pub cbSize: u16,
}

#[repr(C, packed)]
pub struct WAVEFORMATEXTENSIBLE {
    pub Format: WAVEFORMATEX,
    pub Samples: u16,
    pub dwChannelMask: u32,
    pub SubFormat: GUID,
}

pub type PFLS_CALLBACK_FUNCTION = Option<unsafe extern "system" fn(*mut c_void)>;
pub type PVECTORED_EXCEPTION_HANDLER =
    Option<unsafe extern "system" fn(*mut EXCEPTION_POINTERS) -> i32>;

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn GetLastError() -> u32;
    pub fn GetCurrentProcess() -> HANDLE;
    pub fn GetModuleHandleW(lpModuleName: *const u16) -> HMODULE;
    pub fn LoadLibraryW(lpLibFileName: *const u16) -> HMODULE;
    pub fn FreeLibrary(hLibModule: HMODULE) -> BOOL;
    pub fn GetProcAddress(hModule: HMODULE, lpProcName: *const i8) -> *const c_void;
    pub fn GetSystemInfo(lpSystemInfo: *mut SYSTEM_INFO);
    pub fn QueryPerformanceFrequency(lpFrequency: *mut i64) -> BOOL;
    pub fn QueryPerformanceCounter(lpPerformanceCount: *mut i64) -> BOOL;
    pub fn Sleep(dwMilliseconds: u32);
    pub fn CloseHandle(hObject: HANDLE) -> BOOL;
    pub fn CreateEventW(
        lpEventAttributes: *mut c_void,
        bManualReset: BOOL,
        bInitialState: BOOL,
        lpName: *const u16,
    ) -> HANDLE;
    pub fn WaitForSingleObject(hHandle: HANDLE, dwMilliseconds: u32) -> u32;
    pub fn CreateWaitableTimerExW(
        lpTimerAttributes: *mut c_void,
        lpTimerName: *const u16,
        dwFlags: u32,
        dwDesiredAccess: u32,
    ) -> HANDLE;
    pub fn SetWaitableTimer(
        hTimer: HANDLE,
        lpDueTime: *const i64,
        lPeriod: i32,
        pfnCompletionRoutine: *const c_void,
        lpArgToCompletionRoutine: *mut c_void,
        fResume: BOOL,
    ) -> BOOL;
    pub fn InitializeSRWLock(SRWLock: *mut SRWLOCK);
    pub fn AcquireSRWLockExclusive(SRWLock: *mut SRWLOCK);
    pub fn ReleaseSRWLockExclusive(SRWLock: *mut SRWLOCK);
    pub fn AcquireSRWLockShared(SRWLock: *mut SRWLOCK);
    pub fn ReleaseSRWLockShared(SRWLock: *mut SRWLOCK);
    pub fn InitializeConditionVariable(ConditionVariable: *mut CONDITION_VARIABLE);
    pub fn SleepConditionVariableSRW(
        ConditionVariable: *mut CONDITION_VARIABLE,
        SRWLock: *mut SRWLOCK,
        dwMilliseconds: u32,
        Flags: u32,
    ) -> BOOL;
    pub fn WakeConditionVariable(ConditionVariable: *mut CONDITION_VARIABLE);
    pub fn WakeAllConditionVariable(ConditionVariable: *mut CONDITION_VARIABLE);
    pub fn TlsAlloc() -> u32;
    pub fn TlsSetValue(dwTlsIndex: u32, lpTlsValue: *mut c_void) -> BOOL;
    pub fn TlsGetValue(dwTlsIndex: u32) -> *mut c_void;
    pub fn TlsFree(dwTlsIndex: u32) -> BOOL;
    pub fn FlsAlloc(lpCallback: PFLS_CALLBACK_FUNCTION) -> u32;
    pub fn FlsSetValue(dwFlsIndex: u32, lpFlsData: *mut c_void) -> BOOL;
    pub fn FlsGetValue(dwFlsIndex: u32) -> *mut c_void;
    pub fn FlsFree(dwFlsIndex: u32) -> BOOL;
    pub fn AddVectoredExceptionHandler(
        First: u32,
        Handler: PVECTORED_EXCEPTION_HANDLER,
    ) -> *mut c_void;
    pub fn RemoveVectoredExceptionHandler(Handle: *mut c_void) -> u32;
    pub fn VirtualAlloc(
        lpAddress: *mut c_void,
        dwSize: usize,
        flAllocationType: u32,
        flProtect: u32,
    ) -> *mut c_void;
    pub fn VirtualFree(lpAddress: *mut c_void, dwSize: usize, dwFreeType: u32) -> BOOL;
    pub fn VirtualProtect(
        lpAddress: *mut c_void,
        dwSize: usize,
        flNewProtect: u32,
        lpflOldProtect: *mut u32,
    ) -> BOOL;
    pub fn VirtualQuery(
        lpAddress: *const c_void,
        lpBuffer: *mut MEMORY_BASIC_INFORMATION,
        dwLength: usize,
    ) -> usize;
    pub fn FlushInstructionCache(
        hProcess: HANDLE,
        lpBaseAddress: *const c_void,
        dwSize: usize,
    ) -> BOOL;
    pub fn CreateFileW(
        lpFileName: *const u16,
        dwDesiredAccess: u32,
        dwShareMode: u32,
        lpSecurityAttributes: *mut c_void,
        dwCreationDisposition: u32,
        dwFlagsAndAttributes: u32,
        hTemplateFile: HANDLE,
    ) -> HANDLE;
    pub fn ReadFile(
        hFile: HANDLE,
        lpBuffer: *mut c_void,
        nNumberOfBytesToRead: u32,
        lpNumberOfBytesRead: *mut u32,
        lpOverlapped: *mut OVERLAPPED,
    ) -> BOOL;
    pub fn CreateIoCompletionPort(
        FileHandle: HANDLE,
        ExistingCompletionPort: HANDLE,
        CompletionKey: usize,
        NumberOfConcurrentThreads: u32,
    ) -> HANDLE;
    pub fn GetQueuedCompletionStatus(
        CompletionPort: HANDLE,
        lpNumberOfBytesTransferred: *mut u32,
        lpCompletionKey: *mut usize,
        lpOverlapped: *mut *mut OVERLAPPED,
        dwMilliseconds: u32,
    ) -> BOOL;
    pub fn FindFirstFileW(lpFileName: *const u16, lpFindFileData: *mut WIN32_FIND_DATAW) -> HANDLE;
    pub fn FindNextFileW(hFindFile: HANDLE, lpFindFileData: *mut WIN32_FIND_DATAW) -> BOOL;
    pub fn FindClose(hFindFile: HANDLE) -> BOOL;
    pub fn WaitForMultipleObjects(
        nCount: u32,
        lpHandles: *const HANDLE,
        bWaitAll: BOOL,
        dwMilliseconds: u32,
    ) -> u32;
    pub fn CreateSemaphoreW(
        lpSemaphoreAttributes: *mut c_void,
        lInitialCount: i32,
        lMaximumCount: i32,
        lpName: *const u16,
    ) -> HANDLE;
    pub fn ReleaseSemaphore(
        hSemaphore: HANDLE,
        lReleaseCount: i32,
        lpPreviousCount: *mut i32,
    ) -> BOOL;
    pub fn SetEvent(hEvent: HANDLE) -> BOOL;
    pub fn ResetEvent(hEvent: HANDLE) -> BOOL;
    pub fn SwitchToThread() -> BOOL;
    pub fn HeapCreate(flOptions: u32, dwInitialSize: usize, dwMaximumSize: usize) -> HANDLE;
    pub fn HeapDestroy(hHeap: HANDLE) -> BOOL;
    pub fn HeapAlloc(hHeap: HANDLE, dwFlags: u32, dwBytes: usize) -> *mut c_void;
    pub fn HeapReAlloc(
        hHeap: HANDLE,
        dwFlags: u32,
        lpMem: *mut c_void,
        dwBytes: usize,
    ) -> *mut c_void;
    pub fn HeapFree(hHeap: HANDLE, dwFlags: u32, lpMem: *mut c_void) -> BOOL;
    pub fn WriteFile(
        hFile: HANDLE,
        lpBuffer: *const c_void,
        nNumberOfBytesToWrite: u32,
        lpNumberOfBytesWritten: *mut u32,
        lpOverlapped: *mut OVERLAPPED,
    ) -> BOOL;
    pub fn DeleteFileW(lpFileName: *const u16) -> BOOL;
    pub fn CreateDirectoryW(lpPathName: *const u16, lpSecurityAttributes: *mut c_void) -> BOOL;
    pub fn RemoveDirectoryW(lpPathName: *const u16) -> BOOL;
    pub fn GetFileAttributesExW(
        lpFileName: *const u16,
        fInfoLevelId: u32,
        lpFileInformation: *mut c_void,
    ) -> BOOL;
    pub fn GetFileSizeEx(hFile: HANDLE, lpFileSize: *mut i64) -> BOOL;
    pub fn GetOverlappedResult(
        hFile: HANDLE,
        lpOverlapped: *mut OVERLAPPED,
        lpNumberOfBytesTransferred: *mut u32,
        bWait: BOOL,
    ) -> BOOL;
    pub fn GetCurrentProcessId() -> u32;
    pub fn CreateNamedPipeW(
        lpName: *const u16,
        dwOpenMode: u32,
        dwPipeMode: u32,
        nMaxInstances: u32,
        nOutBufferSize: u32,
        nInBufferSize: u32,
        nDefaultTimeOut: u32,
        lpSecurityAttributes: *mut c_void,
    ) -> HANDLE;
}

#[link(name = "bcrypt")]
unsafe extern "system" {
    pub fn BCryptGenRandom(
        hAlgorithm: *mut c_void,
        pbBuffer: *mut u8,
        cbBuffer: u32,
        dwFlags: u32,
    ) -> i32;
}

#[link(name = "ole32")]
unsafe extern "system" {
    pub fn CoInitializeEx(pvReserved: *mut c_void, dwCoInit: u32) -> HRESULT;
    pub fn CoUninitialize();
    pub fn CoCreateInstance(
        rclsid: *const GUID,
        pUnkOuter: *mut c_void,
        dwClsContext: u32,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT;
    pub fn CoTaskMemFree(pv: *mut c_void);
}

#[link(name = "user32")]
unsafe extern "system" {
    pub fn RegisterClassExW(lpwcx: *const WNDCLASSEXW) -> ATOM;
    pub fn UnregisterClassW(lpClassName: *const u16, hInstance: HINSTANCE) -> BOOL;
    pub fn CreateWindowExW(
        dwExStyle: u32,
        lpClassName: *const u16,
        lpWindowName: *const u16,
        dwStyle: u32,
        X: i32,
        Y: i32,
        nWidth: i32,
        nHeight: i32,
        hWndParent: HWND,
        hMenu: HANDLE,
        hInstance: HINSTANCE,
        lpParam: *mut c_void,
    ) -> HWND;
    pub fn DestroyWindow(hWnd: HWND) -> BOOL;
    pub fn ShowWindow(hWnd: HWND, nCmdShow: i32) -> BOOL;
    pub fn SetWindowPos(
        hWnd: HWND,
        hWndInsertAfter: HWND,
        X: i32,
        Y: i32,
        cx: i32,
        cy: i32,
        uFlags: u32,
    ) -> BOOL;
    pub fn SetWindowTextW(hWnd: HWND, lpString: *const u16) -> BOOL;
    pub fn AdjustWindowRectEx(lpRect: *mut RECT, dwStyle: u32, bMenu: BOOL, dwExStyle: u32)
    -> BOOL;
    pub fn GetClientRect(hWnd: HWND, lpRect: *mut RECT) -> BOOL;
    pub fn PeekMessageW(
        lpMsg: *mut MSG,
        hWnd: HWND,
        wMsgFilterMin: u32,
        wMsgFilterMax: u32,
        wRemoveMsg: u32,
    ) -> BOOL;
    pub fn TranslateMessage(lpMsg: *const MSG) -> BOOL;
    pub fn DispatchMessageW(lpMsg: *const MSG) -> LRESULT;
    pub fn DefWindowProcW(hWnd: HWND, Msg: u32, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub fn PostQuitMessage(nExitCode: i32);
    pub fn BeginPaint(hWnd: HWND, lpPaint: *mut PAINTSTRUCT) -> HDC;
    pub fn EndPaint(hWnd: HWND, lpPaint: *const PAINTSTRUCT) -> BOOL;
    pub fn GetDC(hWnd: HWND) -> HDC;
    pub fn ReleaseDC(hWnd: HWND, hDC: HDC) -> i32;
    pub fn LoadCursorW(hInstance: HINSTANCE, lpCursorName: *const u16) -> HCURSOR;
    pub fn GetAsyncKeyState(vKey: i32) -> i16;
    pub fn IsIconic(hWnd: HWND) -> BOOL;
    pub fn SendMessageW(hWnd: HWND, Msg: u32, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub fn GetSystemMetrics(nIndex: i32) -> i32;
    pub fn SystemParametersInfoW(
        uiAction: u32,
        uiParam: u32,
        pvParam: *mut c_void,
        fWinIni: u32,
    ) -> BOOL;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    pub fn StretchDIBits(
        hdc: HDC,
        xDest: i32,
        yDest: i32,
        DestWidth: i32,
        DestHeight: i32,
        xSrc: i32,
        ySrc: i32,
        SrcWidth: i32,
        SrcHeight: i32,
        lpBits: *const c_void,
        lpbmi: *const BITMAPINFO,
        iUsage: u32,
        rop: u32,
    ) -> i32;
}

#[link(name = "ws2_32")]
unsafe extern "system" {
    pub fn WSAStartup(wVersionRequired: u16, lpWSAData: *mut WSADATA) -> i32;
    pub fn WSACleanup() -> i32;
    pub fn socket(af: i32, sock_type: i32, protocol: i32) -> SOCKET;
    pub fn closesocket(s: SOCKET) -> i32;
    pub fn bind(s: SOCKET, name: *const SOCKADDR_IN, namelen: i32) -> i32;
    pub fn listen(s: SOCKET, backlog: i32) -> i32;
    pub fn accept(s: SOCKET, addr: *mut SOCKADDR_IN, addrlen: *mut i32) -> SOCKET;
    pub fn connect(s: SOCKET, name: *const SOCKADDR_IN, namelen: i32) -> i32;
    pub fn getsockname(s: SOCKET, name: *mut SOCKADDR_IN, namelen: *mut i32) -> i32;
    pub fn send(s: SOCKET, buf: *const u8, len: i32, flags: i32) -> i32;
    pub fn recv(s: SOCKET, buf: *mut u8, len: i32, flags: i32) -> i32;
    pub fn WSAGetLastError() -> i32;
    pub fn ioctlsocket(s: SOCKET, cmd: i32, argp: *mut u32) -> i32;
    pub fn sendto(
        s: SOCKET,
        buf: *const u8,
        len: i32,
        flags: i32,
        to: *const SOCKADDR_IN,
        tolen: i32,
    ) -> i32;
    pub fn recvfrom(
        s: SOCKET,
        buf: *mut u8,
        len: i32,
        flags: i32,
        from: *mut SOCKADDR_IN,
        fromlen: *mut i32,
    ) -> i32;
    pub fn select(
        nfds: i32,
        readfds: *mut FD_SET,
        writefds: *mut FD_SET,
        exceptfds: *mut FD_SET,
        timeout: *const TIMEVAL,
    ) -> i32;
}

/// Encodes a Rust string slice into null-terminated UTF-16.
pub fn to_wide(s: &str) -> Vec<u16> {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    v
}

/// Decodes a null-terminated UTF-16 buffer into a Rust `String`.
pub fn from_wide_z(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

/// Resolves an exported symbol from an already-loaded or newly-loaded DLL.
///
/// # Safety
/// `proc_name` must be a null-terminated ASCII C string.
pub unsafe fn resolve_proc(dll_name: &str, proc_name: &[u8]) -> Option<*const c_void> {
    let wide = to_wide(dll_name);
    let mut hmod = unsafe { GetModuleHandleW(wide.as_ptr()) };
    if hmod.is_null() {
        hmod = unsafe { LoadLibraryW(wide.as_ptr()) };
    }
    if hmod.is_null() {
        return None;
    }
    let sym = unsafe { GetProcAddress(hmod, proc_name.as_ptr() as *const i8) };
    if sym.is_null() { None } else { Some(sym) }
}

pub type DpiAwarenessContext = *mut c_void;
pub const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE: DpiAwarenessContext =
    -3isize as DpiAwarenessContext;
pub const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: DpiAwarenessContext =
    -4isize as DpiAwarenessContext;
pub type SetThreadDpiAwarenessContext =
    unsafe extern "system" fn(DpiAwarenessContext) -> DpiAwarenessContext;
type GetDpiForWindow = unsafe extern "system" fn(HWND) -> u32;
type AdjustWindowRectExForDpi = unsafe extern "system" fn(*mut RECT, u32, BOOL, u32, u32) -> BOOL;
type GetWindowRect = unsafe extern "system" fn(HWND, *mut RECT) -> BOOL;
type GetWindowInfo = unsafe extern "system" fn(HWND, *mut WINDOWINFO) -> BOOL;
type MonitorFromWindow = unsafe extern "system" fn(HWND, u32) -> HMONITOR;
type GetMonitorInfoW = unsafe extern "system" fn(HMONITOR, *mut MONITORINFO) -> BOOL;
type IsWindowVisible = unsafe extern "system" fn(HWND) -> BOOL;

pub struct WindowProbeFns {
    pub set_context: Option<SetThreadDpiAwarenessContext>,
    pub get_dpi: Option<GetDpiForWindow>,
    pub adjust_rect: Option<AdjustWindowRectExForDpi>,
    pub window_rect: Option<GetWindowRect>,
    pub window_info: Option<GetWindowInfo>,
    pub monitor_from_window: Option<MonitorFromWindow>,
    pub monitor_info: Option<GetMonitorInfoW>,
    pub is_visible: Option<IsWindowVisible>,
}

impl WindowProbeFns {
    pub fn load() -> Self {
        // User32 is already loaded by the static imports. Resolve the probe's
        // new entry points individually for incomplete compatibility layers.
        macro_rules! proc {
            ($name:ident) => {
                unsafe {
                    resolve_proc("user32.dll", concat!(stringify!($name), "\0").as_bytes())
                        .map(|p| std::mem::transmute::<*const c_void, $name>(p))
                }
            };
        }
        Self {
            set_context: proc!(SetThreadDpiAwarenessContext),
            get_dpi: proc!(GetDpiForWindow),
            adjust_rect: proc!(AdjustWindowRectExForDpi),
            window_rect: proc!(GetWindowRect),
            window_info: proc!(GetWindowInfo),
            monitor_from_window: proc!(MonitorFromWindow),
            monitor_info: proc!(GetMonitorInfoW),
            is_visible: proc!(IsWindowVisible),
        }
    }
}

/// Dynamically resolved `WaitOnAddress` family (works on kernelbase or api-ms-win-core-synch).
pub struct WaitOnAddressFns {
    pub wait: unsafe extern "system" fn(*const c_void, *const c_void, usize, u32) -> BOOL,
    pub wake_single: unsafe extern "system" fn(*const c_void),
    pub wake_all: unsafe extern "system" fn(*const c_void),
}

impl WaitOnAddressFns {
    pub fn load() -> Option<Self> {
        for dll in ["api-ms-win-core-synch-l1-2-0.dll", "kernelbase.dll"] {
            unsafe {
                if let (Some(w), Some(ws), Some(wa)) = (
                    resolve_proc(dll, b"WaitOnAddress\0"),
                    resolve_proc(dll, b"WakeByAddressSingle\0"),
                    resolve_proc(dll, b"WakeByAddressAll\0"),
                ) {
                    return Some(Self {
                        wait: std::mem::transmute::<
                            *const c_void,
                            unsafe extern "system" fn(
                                *const c_void,
                                *const c_void,
                                usize,
                                u32,
                            ) -> BOOL,
                        >(w),
                        wake_single: std::mem::transmute::<
                            *const c_void,
                            unsafe extern "system" fn(*const c_void),
                        >(ws),
                        wake_all: std::mem::transmute::<
                            *const c_void,
                            unsafe extern "system" fn(*const c_void),
                        >(wa),
                    });
                }
            }
        }
        None
    }
}

pub type RtlLookupFunctionEntryFn =
    unsafe extern "system" fn(u64, *mut u64, *mut c_void) -> *const RUNTIME_FUNCTION;

pub fn resolve_rtl_lookup_function_entry() -> Option<RtlLookupFunctionEntryFn> {
    for dll in ["kernel32.dll", "ntdll.dll"] {
        unsafe {
            if let Some(p) = resolve_proc(dll, b"RtlLookupFunctionEntry\0") {
                return Some(std::mem::transmute::<*const c_void, RtlLookupFunctionEntryFn>(p));
            }
        }
    }
    None
}

pub type XInputGetStateFn = unsafe extern "system" fn(u32, *mut XINPUT_STATE) -> u32;
pub type XInputSetStateFn = unsafe extern "system" fn(u32, *const XINPUT_VIBRATION) -> u32;
pub type CancelIoExFn = unsafe extern "system" fn(HANDLE, *mut OVERLAPPED) -> BOOL;
pub type GetLogicalProcessorInformationExFn =
    unsafe extern "system" fn(u32, *mut c_void, *mut u32) -> BOOL;

pub fn load_xinput_get_state() -> Option<(&'static str, XInputGetStateFn)> {
    for dll in ["xinput1_4.dll", "xinput1_3.dll", "xinput9_1_0.dll"] {
        unsafe {
            if let Some(p) = resolve_proc(dll, b"XInputGetState\0") {
                return Some((
                    dll,
                    std::mem::transmute::<*const c_void, XInputGetStateFn>(p),
                ));
            }
        }
    }
    None
}

pub fn load_xinput_set_state() -> Option<(&'static str, XInputSetStateFn)> {
    for dll in ["xinput1_4.dll", "xinput1_3.dll", "xinput9_1_0.dll"] {
        unsafe {
            if let Some(p) = resolve_proc(dll, b"XInputSetState\0") {
                return Some((
                    dll,
                    std::mem::transmute::<*const c_void, XInputSetStateFn>(p),
                ));
            }
        }
    }
    None
}

pub fn resolve_cancel_io_ex() -> Option<CancelIoExFn> {
    unsafe {
        resolve_proc("kernel32.dll", b"CancelIoEx\0")
            .map(|p| std::mem::transmute::<*const c_void, CancelIoExFn>(p))
    }
}

pub fn resolve_get_logical_processor_info_ex() -> Option<GetLogicalProcessorInformationExFn> {
    unsafe {
        resolve_proc("kernel32.dll", b"GetLogicalProcessorInformationEx\0")
            .map(|p| std::mem::transmute::<*const c_void, GetLogicalProcessorInformationExFn>(p))
    }
}

/// High-resolution monotonic timestamp helper using `QueryPerformanceCounter`.
pub struct QpcClock {
    freq: i64,
}

impl Default for QpcClock {
    fn default() -> Self {
        Self::new()
    }
}

impl QpcClock {
    pub fn new() -> Self {
        let mut freq = 1i64;
        unsafe {
            QueryPerformanceFrequency(&mut freq);
        }
        Self { freq: freq.max(1) }
    }

    pub fn now_ticks(&self) -> i64 {
        let mut t = 0i64;
        unsafe {
            QueryPerformanceCounter(&mut t);
        }
        t
    }

    pub fn elapsed_ms(&self, start: i64, end: i64) -> f64 {
        ((end - start) as f64) * 1000.0 / (self.freq as f64)
    }

    pub fn freq(&self) -> i64 {
        self.freq
    }
}
