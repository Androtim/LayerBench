//! Direct Win64 DXGI, D3D12, and D3DCompiler COM vtable bindings and safe RAII wrappers.
#![allow(non_snake_case, non_camel_case_types)]

use super::ffi::{BOOL, GUID, HANDLE, HRESULT, HWND, RECT, resolve_proc};
use std::ffi::c_void;
use std::marker::PhantomData;
use std::ptr;

pub const DXGI_FORMAT_UNKNOWN: u32 = 0;
pub const DXGI_FORMAT_R32G32B32A32_FLOAT: u32 = 2;
pub const DXGI_FORMAT_R32G32B32_FLOAT: u32 = 6;
pub const DXGI_FORMAT_R16G16B16A16_FLOAT: u32 = 10;
pub const DXGI_FORMAT_R32G32_FLOAT: u32 = 16;
pub const DXGI_FORMAT_R8G8B8A8_UNORM: u32 = 28;
pub const DXGI_FORMAT_R32_TYPELESS: u32 = 39;
pub const DXGI_FORMAT_D32_FLOAT: u32 = 40;
pub const DXGI_FORMAT_R32_FLOAT: u32 = 41;
pub const DXGI_FORMAT_R32_UINT: u32 = 42;

pub const DXGI_ADAPTER_FLAG_SOFTWARE: u32 = 2;
pub const DXGI_MEMORY_SEGMENT_GROUP_LOCAL: u32 = 0;
pub const DXGI_USAGE_RENDER_TARGET_OUTPUT: u32 = 1 << 5;
pub const DXGI_SWAP_EFFECT_FLIP_DISCARD: u32 = 4;
pub const DXGI_SCALING_STRETCH: u32 = 0;
pub const DXGI_ALPHA_MODE_IGNORE: u32 = 3;

pub const D3D_FEATURE_LEVEL_11_0: u32 = 0xb000;
pub const D3D_FEATURE_LEVEL_11_1: u32 = 0xb100;
pub const D3D_FEATURE_LEVEL_12_0: u32 = 0xc000;
pub const D3D_FEATURE_LEVEL_12_1: u32 = 0xc100;
pub const D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST: u32 = 4;

pub const D3D12_COMMAND_LIST_TYPE_DIRECT: u32 = 0;
pub const D3D12_COMMAND_LIST_TYPE_COMPUTE: u32 = 2;
pub const D3D12_COMMAND_LIST_TYPE_COPY: u32 = 3;
pub const D3D12_HEAP_TYPE_DEFAULT: u32 = 1;
pub const D3D12_HEAP_TYPE_UPLOAD: u32 = 2;
pub const D3D12_HEAP_TYPE_READBACK: u32 = 3;
pub const D3D12_HEAP_FLAG_NONE: u32 = 0;
pub const D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS: u32 = 0xc0;
pub const D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES: u32 = 0x44;

pub const D3D12_RESOURCE_DIMENSION_BUFFER: u32 = 1;
pub const D3D12_RESOURCE_DIMENSION_TEXTURE2D: u32 = 3;
pub const D3D12_TEXTURE_LAYOUT_UNKNOWN: u32 = 0;
pub const D3D12_TEXTURE_LAYOUT_ROW_MAJOR: u32 = 1;
pub const D3D12_RESOURCE_FLAG_NONE: u32 = 0;
pub const D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET: u32 = 0x1;
pub const D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL: u32 = 0x2;
pub const D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS: u32 = 0x4;
pub const D3D12_SMALL_RESOURCE_PLACEMENT_ALIGNMENT: u64 = 4096;

pub const D3D12_RESOURCE_STATE_COMMON: u32 = 0;
pub const D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER: u32 = 0x1;
pub const D3D12_RESOURCE_STATE_INDEX_BUFFER: u32 = 0x2;
pub const D3D12_RESOURCE_STATE_RENDER_TARGET: u32 = 0x4;
pub const D3D12_RESOURCE_STATE_UNORDERED_ACCESS: u32 = 0x8;
pub const D3D12_RESOURCE_STATE_DEPTH_WRITE: u32 = 0x10;
pub const D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE: u32 = 0x40;
pub const D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE: u32 = 0x80;
pub const D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE: u32 = 0x40 | 0x80;
pub const D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT: u32 = 0x200;
pub const D3D12_RESOURCE_STATE_COPY_DEST: u32 = 0x400;
pub const D3D12_RESOURCE_STATE_COPY_SOURCE: u32 = 0x800;
pub const D3D12_RESOURCE_STATE_GENERIC_READ: u32 = 0x1 | 0x2 | 0x40 | 0x80 | 0x200 | 0x800;
pub const D3D12_RESOURCE_STATE_PRESENT: u32 = 0;

pub const D3D12_FEATURE_D3D12_OPTIONS: u32 = 0;
pub const D3D12_FEATURE_FEATURE_LEVELS: u32 = 2;
pub const D3D12_FEATURE_D3D12_OPTIONS1: u32 = 8;
pub const D3D12_FEATURE_D3D12_OPTIONS5: u32 = 27;
pub const D3D12_QUERY_HEAP_TYPE_TIMESTAMP: u32 = 1;
pub const D3D12_QUERY_TYPE_TIMESTAMP: u32 = 2;
pub const D3D12_INDIRECT_ARGUMENT_TYPE_DRAW_INDEXED: u32 = 1;

pub const D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV: u32 = 0;
pub const D3D12_DESCRIPTOR_HEAP_TYPE_RTV: u32 = 2;
pub const D3D12_DESCRIPTOR_HEAP_TYPE_DSV: u32 = 3;
pub const D3D12_DESCRIPTOR_HEAP_FLAG_NONE: u32 = 0;
pub const D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE: u32 = 1;

pub const D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX: u32 = 0;
pub const D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT: u32 = 1;
pub const D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES: u32 = 0xFFFF_FFFF;
pub const D3D12_CLEAR_FLAG_DEPTH: u32 = 0x1;

pub const D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT: u32 = 0x1;
pub const D3D_ROOT_SIGNATURE_VERSION_1: u32 = 1;
pub const D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE: u32 = 0;
pub const D3D12_ROOT_PARAMETER_TYPE_CBV: u32 = 2;
pub const D3D12_DESCRIPTOR_RANGE_TYPE_SRV: u32 = 0;
pub const D3D12_DESCRIPTOR_RANGE_TYPE_UAV: u32 = 1;
pub const D3D12_SHADER_VISIBILITY_ALL: u32 = 0;
pub const D3D12_SHADER_VISIBILITY_PIXEL: u32 = 5;

pub const D3D12_FILTER_MIN_MAG_MIP_POINT: u32 = 0;
pub const D3D12_FILTER_MIN_MAG_MIP_LINEAR: u32 = 0x15;
pub const D3D12_TEXTURE_ADDRESS_MODE_WRAP: u32 = 1;
pub const D3D12_TEXTURE_ADDRESS_MODE_CLAMP: u32 = 3;
pub const D3D12_COMPARISON_FUNC_LESS_EQUAL: u32 = 4;
pub const D3D12_COMPARISON_FUNC_ALWAYS: u32 = 8;
pub const D3D12_FILL_MODE_SOLID: u32 = 3;
pub const D3D12_CULL_MODE_NONE: u32 = 1;
pub const D3D12_CULL_MODE_BACK: u32 = 3;
pub const D3D12_DEPTH_WRITE_MASK_ZERO: u32 = 0;
pub const D3D12_DEPTH_WRITE_MASK_ALL: u32 = 1;
pub const D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE: u32 = 3;
pub const D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING: u32 = 0x1688; // D3D12_ENCODE_SHADER_4_COMPONENT_MAPPING(0,1,2,3)

pub const IID_IDXGIFACTORY4: GUID = GUID::from_u128(
    0x1bc6ea02,
    0xef36,
    0x464f,
    [0xbf, 0x0c, 0x21, 0xca, 0x39, 0xe5, 0x16, 0x8a],
);
pub const IID_IDXGIADAPTER3: GUID = GUID::from_u128(
    0x645967a4,
    0x1392,
    0x4310,
    [0xa7, 0x98, 0x80, 0x53, 0xce, 0x3e, 0x93, 0xfd],
);
pub const IID_IDXGISWAPCHAIN3: GUID = GUID::from_u128(
    0x94d99bdb,
    0xf1f8,
    0x4ab0,
    [0xb2, 0x36, 0x7d, 0xa0, 0x17, 0x0e, 0xda, 0xb1],
);
pub const IID_ID3D12DEVICE: GUID = GUID::from_u128(
    0x189819f1,
    0x1db6,
    0x4b57,
    [0xbe, 0x54, 0x18, 0x21, 0x33, 0x9b, 0x85, 0xf7],
);
pub const IID_ID3D12COMMANDQUEUE: GUID = GUID::from_u128(
    0x0ec870a6,
    0x5d7e,
    0x4c22,
    [0x8c, 0xfc, 0x5b, 0xaa, 0xe0, 0x76, 0x16, 0xed],
);
pub const IID_ID3D12COMMANDALLOCATOR: GUID = GUID::from_u128(
    0x6102dee4,
    0xaf59,
    0x4b09,
    [0xb9, 0x99, 0xb4, 0x4d, 0x73, 0xf0, 0x9b, 0x24],
);
pub const IID_ID3D12GRAPHICSCOMMANDLIST: GUID = GUID::from_u128(
    0x5b160d0f,
    0xac1b,
    0x4185,
    [0x8b, 0xa8, 0xb3, 0xae, 0x42, 0xa5, 0xa4, 0x55],
);
pub const IID_ID3D12DESCRIPTORHEAP: GUID = GUID::from_u128(
    0x8efb471d,
    0x616c,
    0x4f49,
    [0x90, 0xf7, 0x12, 0x7b, 0xb7, 0x63, 0xfa, 0x51],
);
pub const IID_ID3D12RESOURCE: GUID = GUID::from_u128(
    0x696442be,
    0xa72e,
    0x4059,
    [0xbc, 0x79, 0x5b, 0x5c, 0x98, 0x04, 0x0f, 0xad],
);
pub const IID_ID3D12FENCE: GUID = GUID::from_u128(
    0x0a753dcf,
    0xc4d8,
    0x4b91,
    [0xad, 0xf6, 0xbe, 0x5a, 0x60, 0xd9, 0x5a, 0x76],
);
pub const IID_ID3D12ROOTSIGNATURE: GUID = GUID::from_u128(
    0xc54a6b66,
    0x72df,
    0x4ee8,
    [0x8b, 0xe5, 0xa9, 0x46, 0xa1, 0x42, 0x92, 0x14],
);
pub const IID_ID3D12PIPELINESTATE: GUID = GUID::from_u128(
    0x765a30f3,
    0xf624,
    0x4c6f,
    [0xa8, 0x28, 0xac, 0xe9, 0x48, 0x62, 0x24, 0x45],
);
pub const IID_ID3D12HEAP: GUID = GUID::from_u128(
    0x6b3b2502,
    0x6e51,
    0x45b3,
    [0x90, 0xee, 0x98, 0x84, 0x26, 0x5e, 0x8d, 0xf3],
);
pub const IID_ID3D12COMMANDSIGNATURE: GUID = GUID::from_u128(
    0xc36a797c,
    0xec80,
    0x4f0a,
    [0x89, 0x85, 0xa7, 0xb2, 0x47, 0x50, 0x82, 0xd1],
);
pub const IID_ID3D12QUERYHEAP: GUID = GUID::from_u128(
    0x0d9658ae,
    0xed45,
    0x469e,
    [0xa6, 0x1d, 0x97, 0x0e, 0xc5, 0x83, 0xca, 0xb4],
);
pub const IID_ID3D12DEVICE5: GUID = GUID::from_u128(
    0x8b4f173b,
    0x2fea,
    0x4b80,
    [0x8f, 0x58, 0x43, 0x07, 0x19, 0x1a, 0xb9, 0x5d],
);

/// RAII COM pointer wrapper that invokes `IUnknown::Release` (vtable slot 2) on `Drop`.
pub struct ComPtr<T = c_void> {
    ptr: *mut c_void,
    _marker: PhantomData<T>,
}

impl<T> ComPtr<T> {
    /// Wraps a raw COM pointer without calling `AddRef`.
    ///
    /// # Safety
    /// `ptr` must either be null or a valid, owned COM interface pointer.
    pub unsafe fn from_raw(ptr: *mut c_void) -> Option<Self> {
        if ptr.is_null() {
            None
        } else {
            Some(Self {
                ptr,
                _marker: PhantomData,
            })
        }
    }

    pub fn as_ptr(&self) -> *mut c_void {
        self.ptr
    }

    /// Returns the raw vtable pointer for this COM object.
    ///
    /// # Safety
    /// The underlying COM pointer must remain valid and point to a COM object with a vtable.
    pub unsafe fn vtbl(&self) -> *const *const c_void {
        unsafe { *(self.ptr as *const *const *const c_void) }
    }

    /// Queries a secondary COM interface via `IUnknown::QueryInterface`.
    ///
    /// # Safety
    /// `iid` must identify a valid COM interface matching `U`.
    pub unsafe fn query_interface<U>(&self, iid: &GUID) -> Result<ComPtr<U>, HRESULT> {
        let mut out: *mut c_void = ptr::null_mut();
        let f: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT =
            unsafe { std::mem::transmute(*self.vtbl().add(0)) };
        let hr = unsafe { f(self.ptr, iid, &mut out) };
        if hr < 0 {
            Err(hr)
        } else {
            Ok(unsafe { ComPtr::from_raw(out) }.unwrap())
        }
    }
    /// Invokes `IUnknown::AddRef` (vtable slot 1).
    pub fn add_ref(&self) -> u32 {
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void) -> u32 =
                std::mem::transmute(*self.vtbl().add(1));
            f(self.ptr)
        }
    }

    /// Invokes `IUnknown::Release` (vtable slot 2) directly without consuming `self`.
    ///
    /// # Safety
    /// Caller must hold a balanced extra `AddRef` so `self` remains valid until dropped.
    pub unsafe fn release_extra_ref(&self) -> u32 {
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void) -> u32 =
                std::mem::transmute(*self.vtbl().add(2));
            f(self.ptr)
        }
    }
}

impl<T> Drop for ComPtr<T> {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                let release: unsafe extern "system" fn(*mut c_void) -> u32 =
                    std::mem::transmute(*self.vtbl().add(2));
                release(self.ptr);
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct DXGI_SAMPLE_DESC {
    pub Count: u32,
    pub Quality: u32,
}

#[repr(C)]
pub struct DXGI_ADAPTER_DESC1 {
    pub Description: [u16; 128],
    pub VendorId: u32,
    pub DeviceId: u32,
    pub SubSysId: u32,
    pub Revision: u32,
    pub DedicatedVideoMemory: usize,
    pub DedicatedSystemMemory: usize,
    pub SharedSystemMemory: usize,
    pub AdapterLuid: super::ffi::LUID,
    pub Flags: u32,
}

impl Default for DXGI_ADAPTER_DESC1 {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct DXGI_QUERY_VIDEO_MEMORY_INFO {
    pub Budget: u64,
    pub CurrentUsage: u64,
    pub AvailableForReservation: u64,
    pub CurrentReservation: u64,
}

#[repr(C)]
pub struct DXGI_SWAP_CHAIN_DESC1 {
    pub Width: u32,
    pub Height: u32,
    pub Format: u32,
    pub Stereo: BOOL,
    pub SampleDesc: DXGI_SAMPLE_DESC,
    pub BufferUsage: u32,
    pub BufferCount: u32,
    pub Scaling: u32,
    pub SwapEffect: u32,
    pub AlphaMode: u32,
    pub Flags: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_CPU_DESCRIPTOR_HANDLE {
    pub ptr: usize,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_GPU_DESCRIPTOR_HANDLE {
    pub ptr: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_COMMAND_QUEUE_DESC {
    pub Type: u32,
    pub Priority: i32,
    pub Flags: u32,
    pub NodeMask: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_DESCRIPTOR_HEAP_DESC {
    pub Type: u32,
    pub NumDescriptors: u32,
    pub Flags: u32,
    pub NodeMask: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_HEAP_PROPERTIES {
    pub Type: u32,
    pub CPUPageProperty: u32,
    pub MemoryPoolPreference: u32,
    pub CreationNodeMask: u32,
    pub VisibleNodeMask: u32,
}

impl D3D12_HEAP_PROPERTIES {
    pub const fn new(heap_type: u32) -> Self {
        Self {
            Type: heap_type,
            CPUPageProperty: 0,
            MemoryPoolPreference: 0,
            CreationNodeMask: 1,
            VisibleNodeMask: 1,
        }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_RESOURCE_DESC {
    pub Dimension: u32,
    pub Alignment: u64,
    pub Width: u64,
    pub Height: u32,
    pub DepthOrArraySize: u16,
    pub MipLevels: u16,
    pub Format: u32,
    pub SampleDesc: DXGI_SAMPLE_DESC,
    pub Layout: u32,
    pub Flags: u32,
}

impl D3D12_RESOURCE_DESC {
    pub const fn buffer(size_bytes: u64) -> Self {
        Self {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Alignment: 0,
            Width: size_bytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_UNKNOWN,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: D3D12_RESOURCE_FLAG_NONE,
        }
    }

    pub const fn tex2d(
        width: u64,
        height: u32,
        mip_levels: u16,
        format: u32,
        flags: u32,
        alignment: u64,
    ) -> Self {
        Self {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Alignment: alignment,
            Width: width,
            Height: height,
            DepthOrArraySize: 1,
            MipLevels: mip_levels,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: flags,
        }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_RESOURCE_ALLOCATION_INFO {
    pub SizeInBytes: u64,
    pub Alignment: u64,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub union D3D12_CLEAR_VALUE_UNION {
    pub Color: [f32; 4],
    pub DepthStencil: D3D12_DEPTH_STENCIL_VALUE,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_DEPTH_STENCIL_VALUE {
    pub Depth: f32,
    pub Stencil: u8,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct D3D12_CLEAR_VALUE {
    pub Format: u32,
    pub Value: D3D12_CLEAR_VALUE_UNION,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct D3D12_RESOURCE_TRANSITION_BARRIER {
    pub pResource: *mut c_void,
    pub Subresource: u32,
    pub StateBefore: u32,
    pub StateAfter: u32,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct D3D12_RESOURCE_ALIASING_BARRIER {
    pub pResourceBefore: *mut c_void,
    pub pResourceAfter: *mut c_void,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct D3D12_RESOURCE_UAV_BARRIER {
    pub pResource: *mut c_void,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub union D3D12_RESOURCE_BARRIER_UNION {
    pub Transition: D3D12_RESOURCE_TRANSITION_BARRIER,
    pub Aliasing: D3D12_RESOURCE_ALIASING_BARRIER,
    pub UAV: D3D12_RESOURCE_UAV_BARRIER,
    pub RawPad: [u64; 3],
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct D3D12_RESOURCE_BARRIER {
    pub Type: u32,
    pub Flags: u32,
    pub u: D3D12_RESOURCE_BARRIER_UNION,
}

impl D3D12_RESOURCE_BARRIER {
    pub fn transition(res: *mut c_void, before: u32, after: u32) -> Self {
        Self {
            Type: 0, // TRANSITION
            Flags: 0,
            u: D3D12_RESOURCE_BARRIER_UNION {
                Transition: D3D12_RESOURCE_TRANSITION_BARRIER {
                    pResource: res,
                    Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                    StateBefore: before,
                    StateAfter: after,
                },
            },
        }
    }

    pub fn aliasing(before: *mut c_void, after: *mut c_void) -> Self {
        Self {
            Type: 1, // ALIASING
            Flags: 0,
            u: D3D12_RESOURCE_BARRIER_UNION {
                Aliasing: D3D12_RESOURCE_ALIASING_BARRIER {
                    pResourceBefore: before,
                    pResourceAfter: after,
                },
            },
        }
    }

    pub fn uav(res: *mut c_void) -> Self {
        Self {
            Type: 2, // UAV
            Flags: 0,
            u: D3D12_RESOURCE_BARRIER_UNION {
                UAV: D3D12_RESOURCE_UAV_BARRIER { pResource: res },
            },
        }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_HEAP_DESC {
    pub SizeInBytes: u64,
    pub Properties: D3D12_HEAP_PROPERTIES,
    pub Alignment: u64,
    pub Flags: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_FEATURE_DATA_D3D12_OPTIONS {
    pub DoublePrecisionFloatShaderOps: BOOL,
    pub OutputMergerLogicOp: BOOL,
    pub MinPrecisionSupport: u32,
    pub TiledResourcesTier: u32,
    pub ResourceBindingTier: u32,
    pub PSSpecifiedStencilRefSupported: BOOL,
    pub TypedUAVLoadAdditionalFormats: BOOL,
    pub ROVsSupported: BOOL,
    pub ConservativeRasterizationTier: u32,
    pub MaxGPUVirtualAddressBitsPerResource: u32,
    pub StandardSwizzle64KBSupported: BOOL,
    pub CrossNodeSharingTier: u32,
    pub CrossAdapterRowMajorTextureSupported: BOOL,
    pub VPAndRTArrayIndexFromAnyShaderFeedingRasterizerSupportedWithoutGSEmulation: BOOL,
    pub ResourceHeapTier: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_FEATURE_DATA_D3D12_OPTIONS1 {
    pub WaveOps: BOOL,
    pub WaveLaneCountMin: u32,
    pub WaveLaneCountMax: u32,
    pub TotalLaneCount: u32,
    pub ExpandedComputeResourceStates: BOOL,
    pub Int64ShaderOps: BOOL,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_FEATURE_DATA_D3D12_OPTIONS5 {
    pub SRVOnlyTiledResourceTier3: BOOL,
    pub RenderPassesTier: u32,
    pub RaytracingTier: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_QUERY_HEAP_DESC {
    pub Type: u32,
    pub Count: u32,
    pub NodeMask: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
    pub Type: u32,
    pub Flags: u32,
    pub NumDescs: u32,
    pub DescsLayout: u32,
    pub InstanceDescsOrPtr: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO {
    pub ResultDataMaxSizeInBytes: u64,
    pub ScratchDataSizeInBytes: u64,
    pub UpdateScratchDataSizeInBytes: u64,
}

#[repr(C)]
pub struct D3D12_FEATURE_DATA_FEATURE_LEVELS {
    pub NumFeatureLevels: u32,
    pub pFeatureLevelsRequested: *const u32,
    pub MaxSupportedFeatureLevel: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_BUFFER_UAV {
    pub FirstElement: u64,
    pub NumElements: u32,
    pub StructureByteStride: u32,
    pub CounterOffsetInBytes: u64,
    pub Flags: u32,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub union D3D12_UAV_UNION {
    pub Buffer: D3D12_BUFFER_UAV,
    pub Pad: [u64; 4],
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct D3D12_UNORDERED_ACCESS_VIEW_DESC {
    pub Format: u32,
    pub ViewDimension: u32,
    pub u: D3D12_UAV_UNION,
}

impl D3D12_UNORDERED_ACCESS_VIEW_DESC {
    pub fn structured_buffer(num_elements: u32, stride_bytes: u32) -> Self {
        Self {
            Format: DXGI_FORMAT_UNKNOWN,
            ViewDimension: 1, // D3D12_UAV_DIMENSION_BUFFER
            u: D3D12_UAV_UNION {
                Buffer: D3D12_BUFFER_UAV {
                    FirstElement: 0,
                    NumElements: num_elements,
                    StructureByteStride: stride_bytes,
                    CounterOffsetInBytes: 0,
                    Flags: 0,
                },
            },
        }
    }
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct D3D12_COMPUTE_PIPELINE_STATE_DESC {
    pub pRootSignature: *mut c_void,
    pub CS: D3D12_SHADER_BYTECODE,
    pub NodeMask: u32,
    pub CachedPSO: D3D12_CACHED_PIPELINE_STATE,
    pub Flags: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_INDIRECT_ARGUMENT_DESC {
    pub Type: u32,
    pub Pad: [u32; 3],
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct D3D12_COMMAND_SIGNATURE_DESC {
    pub ByteStride: u32,
    pub NumArgumentDescs: u32,
    pub pArgumentDescs: *const D3D12_INDIRECT_ARGUMENT_DESC,
    pub NodeMask: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_DRAW_INDEXED_ARGUMENTS {
    pub IndexCountPerInstance: u32,
    pub InstanceCount: u32,
    pub StartIndexLocation: u32,
    pub BaseVertexLocation: i32,
    pub StartInstanceLocation: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_SUBRESOURCE_FOOTPRINT {
    pub Format: u32,
    pub Width: u32,
    pub Height: u32,
    pub Depth: u32,
    pub RowPitch: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
    pub Offset: u64,
    pub Footprint: D3D12_SUBRESOURCE_FOOTPRINT,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub union D3D12_TEXTURE_COPY_LOCATION_UNION {
    pub PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    pub SubresourceIndex: u32,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct D3D12_TEXTURE_COPY_LOCATION {
    pub pResource: *mut c_void,
    pub Type: u32,
    pub u: D3D12_TEXTURE_COPY_LOCATION_UNION,
}

impl D3D12_TEXTURE_COPY_LOCATION {
    pub fn subresource(res: *mut c_void, index: u32) -> Self {
        Self {
            pResource: res,
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            u: D3D12_TEXTURE_COPY_LOCATION_UNION {
                SubresourceIndex: index,
            },
        }
    }

    pub fn footprint(res: *mut c_void, fp: D3D12_PLACED_SUBRESOURCE_FOOTPRINT) -> Self {
        Self {
            pResource: res,
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            u: D3D12_TEXTURE_COPY_LOCATION_UNION {
                PlacedFootprint: fp,
            },
        }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_RANGE {
    pub Begin: usize,
    pub End: usize,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_VIEWPORT {
    pub TopLeftX: f32,
    pub TopLeftY: f32,
    pub Width: f32,
    pub Height: f32,
    pub MinDepth: f32,
    pub MaxDepth: f32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_VERTEX_BUFFER_VIEW {
    pub BufferLocation: u64,
    pub SizeInBytes: u32,
    pub StrideInBytes: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_INDEX_BUFFER_VIEW {
    pub BufferLocation: u64,
    pub SizeInBytes: u32,
    pub Format: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_BUFFER_SRV {
    pub FirstElement: u64,
    pub NumElements: u32,
    pub StructureByteStride: u32,
    pub Flags: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_TEX2D_SRV {
    pub MostDetailedMip: u32,
    pub MipLevels: u32,
    pub PlaneSlice: u32,
    pub ResourceMinLODClamp: f32,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub union D3D12_SRV_UNION {
    pub Buffer: D3D12_BUFFER_SRV,
    pub Texture2D: D3D12_TEX2D_SRV,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct D3D12_SHADER_RESOURCE_VIEW_DESC {
    pub Format: u32,
    pub ViewDimension: u32,
    pub Shader4ComponentMapping: u32,
    pub u: D3D12_SRV_UNION,
}

impl D3D12_SHADER_RESOURCE_VIEW_DESC {
    pub fn tex2d(format: u32, mip_levels: u32) -> Self {
        Self {
            Format: format,
            ViewDimension: 4, // D3D12_SRV_DIMENSION_TEXTURE2D
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            u: D3D12_SRV_UNION {
                Texture2D: D3D12_TEX2D_SRV {
                    MostDetailedMip: 0,
                    MipLevels: mip_levels,
                    PlaneSlice: 0,
                    ResourceMinLODClamp: 0.0,
                },
            },
        }
    }

    pub fn structured_buffer(num_elements: u32, stride_bytes: u32) -> Self {
        Self {
            Format: DXGI_FORMAT_UNKNOWN,
            ViewDimension: 1, // D3D12_SRV_DIMENSION_BUFFER
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            u: D3D12_SRV_UNION {
                Buffer: D3D12_BUFFER_SRV {
                    FirstElement: 0,
                    NumElements: num_elements,
                    StructureByteStride: stride_bytes,
                    Flags: 0,
                },
            },
        }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_DEPTH_STENCIL_VIEW_DESC {
    pub Format: u32,
    pub ViewDimension: u32,
    pub Flags: u32,
    pub MipSlice: u32,
    pub Pad: [u32; 2],
}

impl D3D12_DEPTH_STENCIL_VIEW_DESC {
    pub const fn tex2d_d32_float() -> Self {
        Self {
            Format: DXGI_FORMAT_D32_FLOAT,
            ViewDimension: 3, // D3D12_DSV_DIMENSION_TEXTURE2D
            Flags: 0,
            MipSlice: 0,
            Pad: [0; 2],
        }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_DESCRIPTOR_RANGE {
    pub RangeType: u32,
    pub NumDescriptors: u32,
    pub BaseShaderRegister: u32,
    pub RegisterSpace: u32,
    pub OffsetInDescriptorsFromTableStart: u32,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct D3D12_ROOT_DESCRIPTOR_TABLE {
    pub NumDescriptorRanges: u32,
    pub pDescriptorRanges: *const D3D12_DESCRIPTOR_RANGE,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct D3D12_ROOT_DESCRIPTOR {
    pub ShaderRegister: u32,
    pub RegisterSpace: u32,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub union D3D12_ROOT_PARAMETER_UNION {
    pub DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE,
    pub Descriptor: D3D12_ROOT_DESCRIPTOR,
    pub RawPad: [u64; 2],
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct D3D12_ROOT_PARAMETER {
    pub ParameterType: u32,
    pub u: D3D12_ROOT_PARAMETER_UNION,
    pub ShaderVisibility: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_STATIC_SAMPLER_DESC {
    pub Filter: u32,
    pub AddressU: u32,
    pub AddressV: u32,
    pub AddressW: u32,
    pub MipLODBias: f32,
    pub MaxAnisotropy: u32,
    pub ComparisonFunc: u32,
    pub BorderColor: u32,
    pub MinLOD: f32,
    pub MaxLOD: f32,
    pub ShaderRegister: u32,
    pub RegisterSpace: u32,
    pub ShaderVisibility: u32,
}

#[repr(C)]
pub struct D3D12_ROOT_SIGNATURE_DESC {
    pub NumParameters: u32,
    pub pParameters: *const D3D12_ROOT_PARAMETER,
    pub NumStaticSamplers: u32,
    pub pStaticSamplers: *const D3D12_STATIC_SAMPLER_DESC,
    pub Flags: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_SHADER_BYTECODE {
    pub pShaderBytecode: *const c_void,
    pub BytecodeLength: usize,
}

#[repr(C)]
pub struct D3D12_STREAM_OUTPUT_DESC {
    pub pSODeclaration: *const c_void,
    pub NumEntries: u32,
    pub pBufferStrides: *const u32,
    pub NumStrides: u32,
    pub RasterizedStream: u32,
}

impl Default for D3D12_STREAM_OUTPUT_DESC {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct D3D12_RENDER_TARGET_BLEND_DESC {
    pub BlendEnable: BOOL,
    pub LogicOpEnable: BOOL,
    pub SrcBlend: u32,
    pub DestBlend: u32,
    pub BlendOp: u32,
    pub SrcBlendAlpha: u32,
    pub DestBlendAlpha: u32,
    pub BlendOpAlpha: u32,
    pub LogicOp: u32,
    pub RenderTargetWriteMask: u8,
}

impl Default for D3D12_RENDER_TARGET_BLEND_DESC {
    fn default() -> Self {
        Self {
            BlendEnable: 0,
            LogicOpEnable: 0,
            SrcBlend: 2,
            DestBlend: 1,
            BlendOp: 1,
            SrcBlendAlpha: 2,
            DestBlendAlpha: 1,
            BlendOpAlpha: 1,
            LogicOp: 4,
            RenderTargetWriteMask: 0x0F,
        }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_BLEND_DESC {
    pub AlphaToCoverageEnable: BOOL,
    pub IndependentBlendEnable: BOOL,
    pub RenderTarget: [D3D12_RENDER_TARGET_BLEND_DESC; 8],
}

impl D3D12_BLEND_DESC {
    pub fn alpha_blend() -> Self {
        let mut d = Self::default();
        d.RenderTarget[0] = D3D12_RENDER_TARGET_BLEND_DESC {
            BlendEnable: 1,
            LogicOpEnable: 0,
            SrcBlend: 5,       // D3D12_BLEND_SRC_ALPHA
            DestBlend: 6,      // D3D12_BLEND_INV_SRC_ALPHA
            BlendOp: 1,        // D3D12_BLEND_OP_ADD
            SrcBlendAlpha: 2,  // D3D12_BLEND_ONE
            DestBlendAlpha: 6, // D3D12_BLEND_INV_SRC_ALPHA
            BlendOpAlpha: 1,
            LogicOp: 4,
            RenderTargetWriteMask: 0x0F,
        };
        d
    }
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct D3D12_RASTERIZER_DESC {
    pub FillMode: u32,
    pub CullMode: u32,
    pub FrontCounterClockwise: BOOL,
    pub DepthBias: i32,
    pub DepthBiasClamp: f32,
    pub SlopeScaledDepthBias: f32,
    pub DepthClipEnable: BOOL,
    pub MultisampleEnable: BOOL,
    pub AntialiasedLineEnable: BOOL,
    pub ForcedSampleCount: u32,
    pub ConservativeRaster: u32,
}

impl Default for D3D12_RASTERIZER_DESC {
    fn default() -> Self {
        Self {
            FillMode: D3D12_FILL_MODE_SOLID,
            CullMode: D3D12_CULL_MODE_BACK,
            FrontCounterClockwise: 0,
            DepthBias: 0,
            DepthBiasClamp: 0.0,
            SlopeScaledDepthBias: 0.0,
            DepthClipEnable: 1,
            MultisampleEnable: 0,
            AntialiasedLineEnable: 0,
            ForcedSampleCount: 0,
            ConservativeRaster: 0,
        }
    }
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct D3D12_DEPTH_STENCILOP_DESC {
    pub StencilFailOp: u32,
    pub StencilDepthFailOp: u32,
    pub StencilPassOp: u32,
    pub StencilFunc: u32,
}

impl Default for D3D12_DEPTH_STENCILOP_DESC {
    fn default() -> Self {
        Self {
            StencilFailOp: 1,
            StencilDepthFailOp: 1,
            StencilPassOp: 1,
            StencilFunc: D3D12_COMPARISON_FUNC_ALWAYS,
        }
    }
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct D3D12_DEPTH_STENCIL_DESC {
    pub DepthEnable: BOOL,
    pub DepthWriteMask: u32,
    pub DepthFunc: u32,
    pub StencilEnable: BOOL,
    pub StencilReadMask: u8,
    pub StencilWriteMask: u8,
    pub FrontFace: D3D12_DEPTH_STENCILOP_DESC,
    pub BackFace: D3D12_DEPTH_STENCILOP_DESC,
}

impl Default for D3D12_DEPTH_STENCIL_DESC {
    fn default() -> Self {
        Self {
            DepthEnable: 1,
            DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ALL,
            DepthFunc: D3D12_COMPARISON_FUNC_LESS_EQUAL,
            StencilEnable: 0,
            StencilReadMask: 0xFF,
            StencilWriteMask: 0xFF,
            FrontFace: D3D12_DEPTH_STENCILOP_DESC::default(),
            BackFace: D3D12_DEPTH_STENCILOP_DESC::default(),
        }
    }
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct D3D12_INPUT_ELEMENT_DESC {
    pub SemanticName: *const i8,
    pub SemanticIndex: u32,
    pub Format: u32,
    pub InputSlot: u32,
    pub AlignedByteOffset: u32,
    pub InputSlotClass: u32,
    pub InstanceDataStepRate: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_INPUT_LAYOUT_DESC {
    pub pInputElementDescs: *const D3D12_INPUT_ELEMENT_DESC,
    pub NumElements: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct D3D12_CACHED_PIPELINE_STATE {
    pub pCachedBlob: *const c_void,
    pub CachedBlobSizeInBytes: usize,
}

#[repr(C)]
pub struct D3D12_GRAPHICS_PIPELINE_STATE_DESC {
    pub pRootSignature: *mut c_void,
    pub VS: D3D12_SHADER_BYTECODE,
    pub PS: D3D12_SHADER_BYTECODE,
    pub DS: D3D12_SHADER_BYTECODE,
    pub HS: D3D12_SHADER_BYTECODE,
    pub GS: D3D12_SHADER_BYTECODE,
    pub StreamOutput: D3D12_STREAM_OUTPUT_DESC,
    pub BlendState: D3D12_BLEND_DESC,
    pub SampleMask: u32,
    pub RasterizerState: D3D12_RASTERIZER_DESC,
    pub DepthStencilState: D3D12_DEPTH_STENCIL_DESC,
    pub InputLayout: D3D12_INPUT_LAYOUT_DESC,
    pub IBStripCutValue: u32,
    pub PrimitiveTopologyType: u32,
    pub NumRenderTargets: u32,
    pub RTVFormats: [u32; 8],
    pub DSVFormat: u32,
    pub SampleDesc: DXGI_SAMPLE_DESC,
    pub NodeMask: u32,
    pub CachedPSO: D3D12_CACHED_PIPELINE_STATE,
    pub Flags: u32,
}

pub type CreateDxgiFactory2Fn =
    unsafe extern "system" fn(u32, *const GUID, *mut *mut c_void) -> HRESULT;
pub type D3d12CreateDeviceFn =
    unsafe extern "system" fn(*mut c_void, u32, *const GUID, *mut *mut c_void) -> HRESULT;
pub type D3d12SerializeRootSigFn = unsafe extern "system" fn(
    *const D3D12_ROOT_SIGNATURE_DESC,
    u32,
    *mut *mut c_void,
    *mut *mut c_void,
) -> HRESULT;
pub type D3dCompileFn = unsafe extern "system" fn(
    *const c_void,
    usize,
    *const i8,
    *const c_void,
    *const c_void,
    *const i8,
    *const i8,
    u32,
    u32,
    *mut *mut c_void,
    *mut *mut c_void,
) -> HRESULT;

/// Dynamically loaded DXGI, D3D12, and D3DCompiler entry points.
pub struct Dx12Procs {
    pub create_dxgi_factory2: CreateDxgiFactory2Fn,
    pub d3d12_create_device: D3d12CreateDeviceFn,
    pub d3d12_serialize_root_signature: D3d12SerializeRootSigFn,
    pub d3d_compile: Option<D3dCompileFn>,
}

impl Dx12Procs {
    pub fn load() -> Result<Self, String> {
        unsafe {
            let f2 = resolve_proc("dxgi.dll", b"CreateDXGIFactory2\0")
                .ok_or_else(|| "Failed to load CreateDXGIFactory2 from dxgi.dll".to_string())?;
            let dev = resolve_proc("d3d12.dll", b"D3D12CreateDevice\0")
                .ok_or_else(|| "Failed to load D3D12CreateDevice from d3d12.dll".to_string())?;
            let ser =
                resolve_proc("d3d12.dll", b"D3D12SerializeRootSignature\0").ok_or_else(|| {
                    "Failed to load D3D12SerializeRootSignature from d3d12.dll".to_string()
                })?;
            let comp = resolve_proc("d3dcompiler_47.dll", b"D3DCompile\0")
                .map(|p| std::mem::transmute::<*const c_void, D3dCompileFn>(p));
            Ok(Self {
                create_dxgi_factory2: std::mem::transmute::<*const c_void, CreateDxgiFactory2Fn>(
                    f2,
                ),
                d3d12_create_device: std::mem::transmute::<*const c_void, D3d12CreateDeviceFn>(dev),
                d3d12_serialize_root_signature: std::mem::transmute::<
                    *const c_void,
                    D3d12SerializeRootSigFn,
                >(ser),
                d3d_compile: comp,
            })
        }
    }
}

pub fn create_dxgi_factory4(procs: &Dx12Procs) -> Result<ComPtr, HRESULT> {
    let mut ptr_out: *mut c_void = ptr::null_mut();
    let hr = unsafe { (procs.create_dxgi_factory2)(0, &IID_IDXGIFACTORY4, &mut ptr_out) };
    if hr < 0 {
        Err(hr)
    } else {
        Ok(unsafe { ComPtr::from_raw(ptr_out) }.unwrap())
    }
}

pub fn factory_enum_adapters1(factory: &ComPtr, index: u32) -> Result<Option<ComPtr>, HRESULT> {
    let mut ptr_out: *mut c_void = ptr::null_mut();
    let f: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HRESULT =
        unsafe { std::mem::transmute(*factory.vtbl().add(12)) };
    let hr = unsafe { f(factory.as_ptr(), index, &mut ptr_out) };
    if hr == -2005270526i32 {
        // DXGI_ERROR_NOT_FOUND (0x887A0002)
        return Ok(None);
    }
    if hr < 0 {
        Err(hr)
    } else {
        Ok(unsafe { ComPtr::from_raw(ptr_out) })
    }
}

pub fn factory_enum_warp_adapter(factory: &ComPtr) -> Result<ComPtr, HRESULT> {
    let mut ptr_out: *mut c_void = ptr::null_mut();
    let f: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT =
        unsafe { std::mem::transmute(*factory.vtbl().add(27)) };
    let iid_adapter1 = GUID::from_u128(
        0x29038f61,
        0x3839,
        0x4626,
        [0x91, 0xfd, 0x08, 0x68, 0x79, 0x01, 0x1a, 0x05],
    );
    let hr = unsafe { f(factory.as_ptr(), &iid_adapter1, &mut ptr_out) };
    if hr < 0 {
        Err(hr)
    } else {
        Ok(unsafe { ComPtr::from_raw(ptr_out) }.unwrap())
    }
}

pub fn adapter_get_desc1(adapter1: &ComPtr) -> Result<DXGI_ADAPTER_DESC1, HRESULT> {
    let mut desc = DXGI_ADAPTER_DESC1::default();
    let f: unsafe extern "system" fn(*mut c_void, *mut DXGI_ADAPTER_DESC1) -> HRESULT =
        unsafe { std::mem::transmute(*adapter1.vtbl().add(10)) };
    let hr = unsafe { f(adapter1.as_ptr(), &mut desc) };
    if hr < 0 { Err(hr) } else { Ok(desc) }
}

pub fn adapter3_query_video_memory_info(
    adapter3: &ComPtr,
    segment_group: u32,
) -> Result<DXGI_QUERY_VIDEO_MEMORY_INFO, HRESULT> {
    let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
    let f: unsafe extern "system" fn(
        *mut c_void,
        u32,
        u32,
        *mut DXGI_QUERY_VIDEO_MEMORY_INFO,
    ) -> HRESULT = unsafe { std::mem::transmute(*adapter3.vtbl().add(14)) };
    let hr = unsafe { f(adapter3.as_ptr(), 0, segment_group, &mut info) };
    if hr < 0 { Err(hr) } else { Ok(info) }
}

pub fn create_d3d12_device(procs: &Dx12Procs, adapter: &ComPtr) -> Result<ComPtr, HRESULT> {
    let mut dev: *mut c_void = ptr::null_mut();
    let hr = unsafe {
        (procs.d3d12_create_device)(
            adapter.as_ptr(),
            D3D_FEATURE_LEVEL_11_0,
            &IID_ID3D12DEVICE,
            &mut dev,
        )
    };
    if hr < 0 {
        Err(hr)
    } else {
        Ok(unsafe { ComPtr::from_raw(dev) }.unwrap())
    }
}

pub fn device_create_command_queue(
    device: &ComPtr,
    desc: &D3D12_COMMAND_QUEUE_DESC,
) -> Result<ComPtr, HRESULT> {
    let mut out: *mut c_void = ptr::null_mut();
    let f: unsafe extern "system" fn(
        *mut c_void,
        *const D3D12_COMMAND_QUEUE_DESC,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT = unsafe { std::mem::transmute(*device.vtbl().add(8)) };
    let hr = unsafe { f(device.as_ptr(), desc, &IID_ID3D12COMMANDQUEUE, &mut out) };
    if hr < 0 {
        Err(hr)
    } else {
        Ok(unsafe { ComPtr::from_raw(out) }.unwrap())
    }
}

pub fn device_create_command_allocator(device: &ComPtr, list_type: u32) -> Result<ComPtr, HRESULT> {
    let mut out: *mut c_void = ptr::null_mut();
    let f: unsafe extern "system" fn(*mut c_void, u32, *const GUID, *mut *mut c_void) -> HRESULT =
        unsafe { std::mem::transmute(*device.vtbl().add(9)) };
    let hr = unsafe {
        f(
            device.as_ptr(),
            list_type,
            &IID_ID3D12COMMANDALLOCATOR,
            &mut out,
        )
    };
    if hr < 0 {
        Err(hr)
    } else {
        Ok(unsafe { ComPtr::from_raw(out) }.unwrap())
    }
}

pub fn device_create_graphics_pso(
    device: &ComPtr,
    desc: &D3D12_GRAPHICS_PIPELINE_STATE_DESC,
) -> Result<ComPtr, HRESULT> {
    let mut out: *mut c_void = ptr::null_mut();
    let f: unsafe extern "system" fn(
        *mut c_void,
        *const D3D12_GRAPHICS_PIPELINE_STATE_DESC,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT = unsafe { std::mem::transmute(*device.vtbl().add(10)) };
    let hr = unsafe { f(device.as_ptr(), desc, &IID_ID3D12PIPELINESTATE, &mut out) };
    if hr < 0 {
        Err(hr)
    } else {
        Ok(unsafe { ComPtr::from_raw(out) }.unwrap())
    }
}

pub fn device_create_compute_pso(
    device: &ComPtr,
    desc: &D3D12_COMPUTE_PIPELINE_STATE_DESC,
) -> Result<ComPtr, HRESULT> {
    let mut out: *mut c_void = ptr::null_mut();
    let f: unsafe extern "system" fn(
        *mut c_void,
        *const D3D12_COMPUTE_PIPELINE_STATE_DESC,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT = unsafe { std::mem::transmute(*device.vtbl().add(11)) };
    let hr = unsafe { f(device.as_ptr(), desc, &IID_ID3D12PIPELINESTATE, &mut out) };
    if hr < 0 {
        Err(hr)
    } else {
        Ok(unsafe { ComPtr::from_raw(out) }.unwrap())
    }
}

/// Invokes `ID3D12Device::CheckFeatureSupport` (vtable slot 13).
///
/// # Safety
/// `data` must point to the matching `D3D12_FEATURE_DATA_*` struct.
pub unsafe fn device_check_feature_support<T>(
    device: &ComPtr,
    feature: u32,
    data: &mut T,
) -> Result<(), HRESULT> {
    let f: unsafe extern "system" fn(*mut c_void, u32, *mut c_void, u32) -> HRESULT =
        unsafe { std::mem::transmute(*device.vtbl().add(13)) };
    let hr = unsafe {
        f(
            device.as_ptr(),
            feature,
            data as *mut T as *mut c_void,
            std::mem::size_of::<T>() as u32,
        )
    };
    if hr < 0 { Err(hr) } else { Ok(()) }
}

pub fn device_create_command_list(
    device: &ComPtr,
    list_type: u32,
    allocator: &ComPtr,
    initial_pso: Option<&ComPtr>,
) -> Result<ComPtr, HRESULT> {
    let mut out: *mut c_void = ptr::null_mut();
    let f: unsafe extern "system" fn(
        *mut c_void,
        u32,
        u32,
        *mut c_void,
        *mut c_void,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT = unsafe { std::mem::transmute(*device.vtbl().add(12)) };
    let pso_ptr = initial_pso.map_or(ptr::null_mut(), ComPtr::as_ptr);
    let hr = unsafe {
        f(
            device.as_ptr(),
            0,
            list_type,
            allocator.as_ptr(),
            pso_ptr,
            &IID_ID3D12GRAPHICSCOMMANDLIST,
            &mut out,
        )
    };
    if hr < 0 {
        Err(hr)
    } else {
        Ok(unsafe { ComPtr::from_raw(out) }.unwrap())
    }
}

pub fn device_create_descriptor_heap(
    device: &ComPtr,
    desc: &D3D12_DESCRIPTOR_HEAP_DESC,
) -> Result<ComPtr, HRESULT> {
    let mut out: *mut c_void = ptr::null_mut();
    let f: unsafe extern "system" fn(
        *mut c_void,
        *const D3D12_DESCRIPTOR_HEAP_DESC,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT = unsafe { std::mem::transmute(*device.vtbl().add(14)) };
    let hr = unsafe { f(device.as_ptr(), desc, &IID_ID3D12DESCRIPTORHEAP, &mut out) };
    if hr < 0 {
        Err(hr)
    } else {
        Ok(unsafe { ComPtr::from_raw(out) }.unwrap())
    }
}

pub fn device_get_descriptor_increment(device: &ComPtr, heap_type: u32) -> u32 {
    let f: unsafe extern "system" fn(*mut c_void, u32) -> u32 =
        unsafe { std::mem::transmute(*device.vtbl().add(15)) };
    unsafe { f(device.as_ptr(), heap_type) }
}

pub fn device_create_root_signature(device: &ComPtr, blob: &[u8]) -> Result<ComPtr, HRESULT> {
    let mut out: *mut c_void = ptr::null_mut();
    let f: unsafe extern "system" fn(
        *mut c_void,
        u32,
        *const c_void,
        usize,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT = unsafe { std::mem::transmute(*device.vtbl().add(16)) };
    let hr = unsafe {
        f(
            device.as_ptr(),
            0,
            blob.as_ptr() as *const c_void,
            blob.len(),
            &IID_ID3D12ROOTSIGNATURE,
            &mut out,
        )
    };
    if hr < 0 {
        Err(hr)
    } else {
        Ok(unsafe { ComPtr::from_raw(out) }.unwrap())
    }
}

pub fn device_create_srv(
    device: &ComPtr,
    resource: &ComPtr,
    desc: &D3D12_SHADER_RESOURCE_VIEW_DESC,
    dest: D3D12_CPU_DESCRIPTOR_HANDLE,
) {
    let f: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *const D3D12_SHADER_RESOURCE_VIEW_DESC,
        D3D12_CPU_DESCRIPTOR_HANDLE,
    ) = unsafe { std::mem::transmute(*device.vtbl().add(18)) };
    unsafe { f(device.as_ptr(), resource.as_ptr(), desc, dest) };
}

pub fn device_create_uav(
    device: &ComPtr,
    resource: &ComPtr,
    desc: &D3D12_UNORDERED_ACCESS_VIEW_DESC,
    dest: D3D12_CPU_DESCRIPTOR_HANDLE,
) {
    let f: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *mut c_void,
        *const D3D12_UNORDERED_ACCESS_VIEW_DESC,
        D3D12_CPU_DESCRIPTOR_HANDLE,
    ) = unsafe { std::mem::transmute(*device.vtbl().add(19)) };
    unsafe {
        f(
            device.as_ptr(),
            resource.as_ptr(),
            ptr::null_mut(),
            desc,
            dest,
        )
    };
}

pub fn device_create_rtv(device: &ComPtr, resource: &ComPtr, dest: D3D12_CPU_DESCRIPTOR_HANDLE) {
    let f: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *const c_void,
        D3D12_CPU_DESCRIPTOR_HANDLE,
    ) = unsafe { std::mem::transmute(*device.vtbl().add(20)) };
    unsafe { f(device.as_ptr(), resource.as_ptr(), ptr::null(), dest) };
}

pub fn device_create_dsv(
    device: &ComPtr,
    resource: &ComPtr,
    desc: Option<&D3D12_DEPTH_STENCIL_VIEW_DESC>,
    dest: D3D12_CPU_DESCRIPTOR_HANDLE,
) {
    let f: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *const D3D12_DEPTH_STENCIL_VIEW_DESC,
        D3D12_CPU_DESCRIPTOR_HANDLE,
    ) = unsafe { std::mem::transmute(*device.vtbl().add(21)) };
    let desc_ptr = desc.map_or(ptr::null(), |d| d as *const _);
    unsafe { f(device.as_ptr(), resource.as_ptr(), desc_ptr, dest) };
}

/// Win64 COM struct-return uses hidden sret pointer in 2nd arg (RDX).
pub fn device_get_resource_allocation_info(
    device: &ComPtr,
    desc: &D3D12_RESOURCE_DESC,
) -> D3D12_RESOURCE_ALLOCATION_INFO {
    let mut out = D3D12_RESOURCE_ALLOCATION_INFO::default();
    let f: unsafe extern "system" fn(
        *mut c_void,
        *mut D3D12_RESOURCE_ALLOCATION_INFO,
        u32,
        u32,
        *const D3D12_RESOURCE_DESC,
    ) -> *mut D3D12_RESOURCE_ALLOCATION_INFO =
        unsafe { std::mem::transmute(*device.vtbl().add(25)) };
    unsafe { f(device.as_ptr(), &mut out, 0, 1, desc) };
    out
}

pub fn device_create_committed_resource(
    device: &ComPtr,
    heap_props: &D3D12_HEAP_PROPERTIES,
    desc: &D3D12_RESOURCE_DESC,
    initial_state: u32,
    clear_value: Option<&D3D12_CLEAR_VALUE>,
) -> Result<ComPtr, HRESULT> {
    let mut out: *mut c_void = ptr::null_mut();
    let f: unsafe extern "system" fn(
        *mut c_void,
        *const D3D12_HEAP_PROPERTIES,
        u32,
        *const D3D12_RESOURCE_DESC,
        u32,
        *const D3D12_CLEAR_VALUE,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT = unsafe { std::mem::transmute(*device.vtbl().add(27)) };
    let cv_ptr = clear_value.map_or(ptr::null(), |c| c as *const _);
    let hr = unsafe {
        f(
            device.as_ptr(),
            heap_props,
            0,
            desc,
            initial_state,
            cv_ptr,
            &IID_ID3D12RESOURCE,
            &mut out,
        )
    };
    if hr < 0 {
        Err(hr)
    } else {
        Ok(unsafe { ComPtr::from_raw(out) }.unwrap())
    }
}

pub fn device_create_heap(device: &ComPtr, desc: &D3D12_HEAP_DESC) -> Result<ComPtr, HRESULT> {
    let mut out: *mut c_void = ptr::null_mut();
    let f: unsafe extern "system" fn(
        *mut c_void,
        *const D3D12_HEAP_DESC,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT = unsafe { std::mem::transmute(*device.vtbl().add(28)) };
    let hr = unsafe { f(device.as_ptr(), desc, &IID_ID3D12HEAP, &mut out) };
    if hr < 0 {
        Err(hr)
    } else {
        Ok(unsafe { ComPtr::from_raw(out) }.unwrap())
    }
}

pub fn device_create_placed_resource(
    device: &ComPtr,
    heap: &ComPtr,
    heap_offset: u64,
    desc: &D3D12_RESOURCE_DESC,
    initial_state: u32,
    clear_value: Option<&D3D12_CLEAR_VALUE>,
) -> Result<ComPtr, HRESULT> {
    let mut out: *mut c_void = ptr::null_mut();
    let f: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        u64,
        *const D3D12_RESOURCE_DESC,
        u32,
        *const D3D12_CLEAR_VALUE,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT = unsafe { std::mem::transmute(*device.vtbl().add(29)) };
    let cv_ptr = clear_value.map_or(ptr::null(), |c| c as *const _);
    let hr = unsafe {
        f(
            device.as_ptr(),
            heap.as_ptr(),
            heap_offset,
            desc,
            initial_state,
            cv_ptr,
            &IID_ID3D12RESOURCE,
            &mut out,
        )
    };
    if hr < 0 {
        Err(hr)
    } else {
        Ok(unsafe { ComPtr::from_raw(out) }.unwrap())
    }
}

pub fn device_get_device_removed_reason(device: &ComPtr) -> HRESULT {
    let f: unsafe extern "system" fn(*mut c_void) -> HRESULT =
        unsafe { std::mem::transmute(*device.vtbl().add(37)) };
    unsafe { f(device.as_ptr()) }
}

pub fn device_create_command_signature(
    device: &ComPtr,
    desc: &D3D12_COMMAND_SIGNATURE_DESC,
    root_sig: Option<&ComPtr>,
) -> Result<ComPtr, HRESULT> {
    let mut out: *mut c_void = ptr::null_mut();
    let f: unsafe extern "system" fn(
        *mut c_void,
        *const D3D12_COMMAND_SIGNATURE_DESC,
        *mut c_void,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT = unsafe { std::mem::transmute(*device.vtbl().add(41)) };
    let rs_ptr = root_sig.map_or(ptr::null_mut(), ComPtr::as_ptr);
    let hr = unsafe {
        f(
            device.as_ptr(),
            desc,
            rs_ptr,
            &IID_ID3D12COMMANDSIGNATURE,
            &mut out,
        )
    };
    if hr < 0 {
        Err(hr)
    } else {
        Ok(unsafe { ComPtr::from_raw(out) }.unwrap())
    }
}

pub fn device_create_query_heap(
    device: &ComPtr,
    desc: &D3D12_QUERY_HEAP_DESC,
) -> Result<ComPtr, HRESULT> {
    let mut out: *mut c_void = ptr::null_mut();
    let f: unsafe extern "system" fn(
        *mut c_void,
        *const D3D12_QUERY_HEAP_DESC,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT = unsafe { std::mem::transmute(*device.vtbl().add(39)) };
    let hr = unsafe { f(device.as_ptr(), desc, &IID_ID3D12QUERYHEAP, &mut out) };
    if hr < 0 {
        Err(hr)
    } else {
        Ok(unsafe { ComPtr::from_raw(out) }.unwrap())
    }
}

pub fn device5_get_rt_prebuild_info(
    device5: &ComPtr,
    inputs: &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS,
) -> D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO {
    let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
    let f: unsafe extern "system" fn(
        *mut c_void,
        *const D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS,
        *mut D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO,
    ) = unsafe { std::mem::transmute(*device5.vtbl().add(63)) };
    unsafe { f(device5.as_ptr(), inputs, &mut info) };
    info
}

/// Queries D3D12 OPTIONS5 raytracing capability (`(supported, raytracing_tier, render_passes_tier)`).
pub fn query_dxr_options5(device: &ComPtr) -> (bool, u32, u32) {
    let mut opts5 = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
    if unsafe { device_check_feature_support(device, D3D12_FEATURE_D3D12_OPTIONS5, &mut opts5) }
        .is_ok()
    {
        (
            opts5.RaytracingTier >= 10,
            opts5.RaytracingTier,
            opts5.RenderPassesTier,
        )
    } else {
        (false, 0, 0)
    }
}

pub fn device_create_fence(device: &ComPtr, initial_value: u64) -> Result<ComPtr, HRESULT> {
    let mut out: *mut c_void = ptr::null_mut();
    let f: unsafe extern "system" fn(
        *mut c_void,
        u64,
        u32,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT = unsafe { std::mem::transmute(*device.vtbl().add(36)) };
    let hr = unsafe {
        f(
            device.as_ptr(),
            initial_value,
            0,
            &IID_ID3D12FENCE,
            &mut out,
        )
    };
    if hr < 0 {
        Err(hr)
    } else {
        Ok(unsafe { ComPtr::from_raw(out) }.unwrap())
    }
}

pub fn device_get_copyable_footprints(
    device: &ComPtr,
    desc: &D3D12_RESOURCE_DESC,
    first_subresource: u32,
    num_subresources: u32,
    layouts: &mut [D3D12_PLACED_SUBRESOURCE_FOOTPRINT],
    num_rows: &mut [u32],
    row_sizes: &mut [u64],
) -> u64 {
    let mut total = 0u64;
    let f: unsafe extern "system" fn(
        *mut c_void,
        *const D3D12_RESOURCE_DESC,
        u32,
        u32,
        u64,
        *mut D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
        *mut u32,
        *mut u64,
        *mut u64,
    ) = unsafe { std::mem::transmute(*device.vtbl().add(38)) };
    unsafe {
        f(
            device.as_ptr(),
            desc,
            first_subresource,
            num_subresources,
            0,
            layouts.as_mut_ptr(),
            num_rows.as_mut_ptr(),
            row_sizes.as_mut_ptr(),
            &mut total,
        );
    }
    total
}

pub fn heap_cpu_start(heap: &ComPtr) -> D3D12_CPU_DESCRIPTOR_HANDLE {
    let mut out = D3D12_CPU_DESCRIPTOR_HANDLE::default();
    let f: unsafe extern "system" fn(
        *mut c_void,
        *mut D3D12_CPU_DESCRIPTOR_HANDLE,
    ) -> *mut D3D12_CPU_DESCRIPTOR_HANDLE = unsafe { std::mem::transmute(*heap.vtbl().add(9)) };
    unsafe { f(heap.as_ptr(), &mut out) };
    out
}

pub fn heap_gpu_start(heap: &ComPtr) -> D3D12_GPU_DESCRIPTOR_HANDLE {
    let mut out = D3D12_GPU_DESCRIPTOR_HANDLE::default();
    let f: unsafe extern "system" fn(
        *mut c_void,
        *mut D3D12_GPU_DESCRIPTOR_HANDLE,
    ) -> *mut D3D12_GPU_DESCRIPTOR_HANDLE = unsafe { std::mem::transmute(*heap.vtbl().add(10)) };
    unsafe { f(heap.as_ptr(), &mut out) };
    out
}

pub fn resource_map(res: &ComPtr, read_range: Option<&D3D12_RANGE>) -> Result<*mut u8, HRESULT> {
    let mut mapped: *mut c_void = ptr::null_mut();
    let f: unsafe extern "system" fn(
        *mut c_void,
        u32,
        *const D3D12_RANGE,
        *mut *mut c_void,
    ) -> HRESULT = unsafe { std::mem::transmute(*res.vtbl().add(8)) };
    let r_ptr = read_range.map_or(ptr::null(), |r| r as *const _);
    let hr = unsafe { f(res.as_ptr(), 0, r_ptr, &mut mapped) };
    if hr < 0 {
        Err(hr)
    } else {
        Ok(mapped as *mut u8)
    }
}

pub fn resource_unmap(res: &ComPtr) {
    let f: unsafe extern "system" fn(*mut c_void, u32, *const D3D12_RANGE) =
        unsafe { std::mem::transmute(*res.vtbl().add(9)) };
    unsafe { f(res.as_ptr(), 0, ptr::null()) };
}

pub fn resource_gpu_va(res: &ComPtr) -> u64 {
    let f: unsafe extern "system" fn(*mut c_void) -> u64 =
        unsafe { std::mem::transmute(*res.vtbl().add(11)) };
    unsafe { f(res.as_ptr()) }
}

pub fn allocator_reset(alloc: &ComPtr) -> Result<(), HRESULT> {
    let f: unsafe extern "system" fn(*mut c_void) -> HRESULT =
        unsafe { std::mem::transmute(*alloc.vtbl().add(8)) };
    let hr = unsafe { f(alloc.as_ptr()) };
    if hr < 0 { Err(hr) } else { Ok(()) }
}

pub fn queue_execute(queue: &ComPtr, cmd_lists: &[*mut c_void]) {
    let f: unsafe extern "system" fn(*mut c_void, u32, *const *mut c_void) =
        unsafe { std::mem::transmute(*queue.vtbl().add(10)) };
    unsafe { f(queue.as_ptr(), cmd_lists.len() as u32, cmd_lists.as_ptr()) };
}

pub fn queue_signal(queue: &ComPtr, fence: &ComPtr, value: u64) -> Result<(), HRESULT> {
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void, u64) -> HRESULT =
        unsafe { std::mem::transmute(*queue.vtbl().add(14)) };
    let hr = unsafe { f(queue.as_ptr(), fence.as_ptr(), value) };
    if hr < 0 { Err(hr) } else { Ok(()) }
}

pub fn queue_wait(queue: &ComPtr, fence: &ComPtr, value: u64) -> Result<(), HRESULT> {
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void, u64) -> HRESULT =
        unsafe { std::mem::transmute(*queue.vtbl().add(15)) };
    let hr = unsafe { f(queue.as_ptr(), fence.as_ptr(), value) };
    if hr < 0 { Err(hr) } else { Ok(()) }
}

pub fn queue_get_timestamp_frequency(queue: &ComPtr) -> Result<u64, HRESULT> {
    let mut freq = 0u64;
    let f: unsafe extern "system" fn(*mut c_void, *mut u64) -> HRESULT =
        unsafe { std::mem::transmute(*queue.vtbl().add(16)) };
    let hr = unsafe { f(queue.as_ptr(), &mut freq) };
    if hr < 0 { Err(hr) } else { Ok(freq) }
}

pub fn fence_completed_value(fence: &ComPtr) -> u64 {
    let f: unsafe extern "system" fn(*mut c_void) -> u64 =
        unsafe { std::mem::transmute(*fence.vtbl().add(8)) };
    unsafe { f(fence.as_ptr()) }
}

/// Registers an OS event handle to be signaled when `fence` reaches `value`.
///
/// # Safety
/// `event` must be a valid Win32 event `HANDLE`.
pub unsafe fn fence_set_event_on_completion(
    fence: &ComPtr,
    value: u64,
    event: HANDLE,
) -> Result<(), HRESULT> {
    let f: unsafe extern "system" fn(*mut c_void, u64, HANDLE) -> HRESULT =
        unsafe { std::mem::transmute(*fence.vtbl().add(9)) };
    let hr = unsafe { f(fence.as_ptr(), value, event) };
    if hr < 0 { Err(hr) } else { Ok(()) }
}

pub fn cmd_close(cmd: &ComPtr) -> Result<(), HRESULT> {
    let f: unsafe extern "system" fn(*mut c_void) -> HRESULT =
        unsafe { std::mem::transmute(*cmd.vtbl().add(9)) };
    let hr = unsafe { f(cmd.as_ptr()) };
    if hr < 0 { Err(hr) } else { Ok(()) }
}

pub fn cmd_reset(cmd: &ComPtr, alloc: &ComPtr, pso: Option<&ComPtr>) -> Result<(), HRESULT> {
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT =
        unsafe { std::mem::transmute(*cmd.vtbl().add(10)) };
    let pso_ptr = pso.map_or(ptr::null_mut(), ComPtr::as_ptr);
    let hr = unsafe { f(cmd.as_ptr(), alloc.as_ptr(), pso_ptr) };
    if hr < 0 { Err(hr) } else { Ok(()) }
}

pub fn cmd_draw_instanced(
    cmd: &ComPtr,
    vertex_count: u32,
    instance_count: u32,
    start_vertex: u32,
    start_instance: u32,
) {
    let f: unsafe extern "system" fn(*mut c_void, u32, u32, u32, u32) =
        unsafe { std::mem::transmute(*cmd.vtbl().add(12)) };
    unsafe {
        f(
            cmd.as_ptr(),
            vertex_count,
            instance_count,
            start_vertex,
            start_instance,
        )
    };
}

pub fn cmd_draw_indexed_instanced(
    cmd: &ComPtr,
    index_count: u32,
    instance_count: u32,
    start_index: u32,
    base_vertex: i32,
    start_instance: u32,
) {
    let f: unsafe extern "system" fn(*mut c_void, u32, u32, u32, i32, u32) =
        unsafe { std::mem::transmute(*cmd.vtbl().add(13)) };
    unsafe {
        f(
            cmd.as_ptr(),
            index_count,
            instance_count,
            start_index,
            base_vertex,
            start_instance,
        )
    };
}

pub fn cmd_dispatch(cmd: &ComPtr, x: u32, y: u32, z: u32) {
    let f: unsafe extern "system" fn(*mut c_void, u32, u32, u32) =
        unsafe { std::mem::transmute(*cmd.vtbl().add(14)) };
    unsafe { f(cmd.as_ptr(), x, y, z) };
}

pub fn cmd_copy_buffer_region(
    cmd: &ComPtr,
    dst: &ComPtr,
    dst_off: u64,
    src: &ComPtr,
    src_off: u64,
    bytes: u64,
) {
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void, u64, *mut c_void, u64, u64) =
        unsafe { std::mem::transmute(*cmd.vtbl().add(15)) };
    unsafe {
        f(
            cmd.as_ptr(),
            dst.as_ptr(),
            dst_off,
            src.as_ptr(),
            src_off,
            bytes,
        )
    };
}

pub fn cmd_copy_texture_region(
    cmd: &ComPtr,
    dst: &D3D12_TEXTURE_COPY_LOCATION,
    src: &D3D12_TEXTURE_COPY_LOCATION,
) {
    let f: unsafe extern "system" fn(
        *mut c_void,
        *const D3D12_TEXTURE_COPY_LOCATION,
        u32,
        u32,
        u32,
        *const D3D12_TEXTURE_COPY_LOCATION,
        *const c_void,
    ) = unsafe { std::mem::transmute(*cmd.vtbl().add(16)) };
    unsafe { f(cmd.as_ptr(), dst, 0, 0, 0, src, ptr::null()) };
}

pub fn cmd_copy_resource(cmd: &ComPtr, dst: &ComPtr, src: &ComPtr) {
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) =
        unsafe { std::mem::transmute(*cmd.vtbl().add(17)) };
    unsafe { f(cmd.as_ptr(), dst.as_ptr(), src.as_ptr()) };
}

pub fn cmd_ia_set_topology(cmd: &ComPtr, topology: u32) {
    let f: unsafe extern "system" fn(*mut c_void, u32) =
        unsafe { std::mem::transmute(*cmd.vtbl().add(20)) };
    unsafe { f(cmd.as_ptr(), topology) };
}

pub fn cmd_rs_set_viewports(cmd: &ComPtr, viewports: &[D3D12_VIEWPORT]) {
    let f: unsafe extern "system" fn(*mut c_void, u32, *const D3D12_VIEWPORT) =
        unsafe { std::mem::transmute(*cmd.vtbl().add(21)) };
    unsafe { f(cmd.as_ptr(), viewports.len() as u32, viewports.as_ptr()) };
}

pub fn cmd_rs_set_scissor_rects(cmd: &ComPtr, rects: &[RECT]) {
    let f: unsafe extern "system" fn(*mut c_void, u32, *const RECT) =
        unsafe { std::mem::transmute(*cmd.vtbl().add(22)) };
    unsafe { f(cmd.as_ptr(), rects.len() as u32, rects.as_ptr()) };
}

pub fn cmd_set_pso(cmd: &ComPtr, pso: &ComPtr) {
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void) =
        unsafe { std::mem::transmute(*cmd.vtbl().add(25)) };
    unsafe { f(cmd.as_ptr(), pso.as_ptr()) };
}

pub fn cmd_resource_barrier(cmd: &ComPtr, barriers: &[D3D12_RESOURCE_BARRIER]) {
    let f: unsafe extern "system" fn(*mut c_void, u32, *const D3D12_RESOURCE_BARRIER) =
        unsafe { std::mem::transmute(*cmd.vtbl().add(26)) };
    unsafe { f(cmd.as_ptr(), barriers.len() as u32, barriers.as_ptr()) };
}

pub fn cmd_set_descriptor_heaps(cmd: &ComPtr, heaps: &[*mut c_void]) {
    let f: unsafe extern "system" fn(*mut c_void, u32, *const *mut c_void) =
        unsafe { std::mem::transmute(*cmd.vtbl().add(28)) };
    unsafe { f(cmd.as_ptr(), heaps.len() as u32, heaps.as_ptr()) };
}

pub fn cmd_set_compute_root_signature(cmd: &ComPtr, root_sig: &ComPtr) {
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void) =
        unsafe { std::mem::transmute(*cmd.vtbl().add(29)) };
    unsafe { f(cmd.as_ptr(), root_sig.as_ptr()) };
}

pub fn cmd_set_graphics_root_signature(cmd: &ComPtr, root_sig: &ComPtr) {
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void) =
        unsafe { std::mem::transmute(*cmd.vtbl().add(30)) };
    unsafe { f(cmd.as_ptr(), root_sig.as_ptr()) };
}

pub fn cmd_set_compute_root_descriptor_table(
    cmd: &ComPtr,
    slot: u32,
    gpu_handle: D3D12_GPU_DESCRIPTOR_HANDLE,
) {
    let f: unsafe extern "system" fn(*mut c_void, u32, D3D12_GPU_DESCRIPTOR_HANDLE) =
        unsafe { std::mem::transmute(*cmd.vtbl().add(31)) };
    unsafe { f(cmd.as_ptr(), slot, gpu_handle) };
}

pub fn cmd_set_graphics_root_descriptor_table(
    cmd: &ComPtr,
    slot: u32,
    gpu_handle: D3D12_GPU_DESCRIPTOR_HANDLE,
) {
    let f: unsafe extern "system" fn(*mut c_void, u32, D3D12_GPU_DESCRIPTOR_HANDLE) =
        unsafe { std::mem::transmute(*cmd.vtbl().add(32)) };
    unsafe { f(cmd.as_ptr(), slot, gpu_handle) };
}

pub fn cmd_set_compute_root_cbv(cmd: &ComPtr, slot: u32, gpu_va: u64) {
    let f: unsafe extern "system" fn(*mut c_void, u32, u64) =
        unsafe { std::mem::transmute(*cmd.vtbl().add(37)) };
    unsafe { f(cmd.as_ptr(), slot, gpu_va) };
}

pub fn cmd_set_graphics_root_cbv(cmd: &ComPtr, slot: u32, gpu_va: u64) {
    let f: unsafe extern "system" fn(*mut c_void, u32, u64) =
        unsafe { std::mem::transmute(*cmd.vtbl().add(38)) };
    unsafe { f(cmd.as_ptr(), slot, gpu_va) };
}

pub fn cmd_ia_set_index_buffer(cmd: &ComPtr, view: &D3D12_INDEX_BUFFER_VIEW) {
    let f: unsafe extern "system" fn(*mut c_void, *const D3D12_INDEX_BUFFER_VIEW) =
        unsafe { std::mem::transmute(*cmd.vtbl().add(43)) };
    unsafe { f(cmd.as_ptr(), view) };
}

pub fn cmd_ia_set_vertex_buffers(cmd: &ComPtr, views: &[D3D12_VERTEX_BUFFER_VIEW]) {
    let f: unsafe extern "system" fn(*mut c_void, u32, u32, *const D3D12_VERTEX_BUFFER_VIEW) =
        unsafe { std::mem::transmute(*cmd.vtbl().add(44)) };
    unsafe { f(cmd.as_ptr(), 0, views.len() as u32, views.as_ptr()) };
}

pub fn cmd_om_set_render_targets(
    cmd: &ComPtr,
    rtv: Option<&D3D12_CPU_DESCRIPTOR_HANDLE>,
    dsv: Option<&D3D12_CPU_DESCRIPTOR_HANDLE>,
) {
    let f: unsafe extern "system" fn(
        *mut c_void,
        u32,
        *const D3D12_CPU_DESCRIPTOR_HANDLE,
        BOOL,
        *const D3D12_CPU_DESCRIPTOR_HANDLE,
    ) = unsafe { std::mem::transmute(*cmd.vtbl().add(46)) };
    let (cnt, rtv_ptr) = match rtv {
        Some(r) => (1u32, r as *const _),
        None => (0u32, ptr::null()),
    };
    let dsv_ptr = dsv.map_or(ptr::null(), |d| d as *const _);
    unsafe { f(cmd.as_ptr(), cnt, rtv_ptr, 1, dsv_ptr) };
}

pub fn cmd_om_set_render_targets_many(
    cmd: &ComPtr,
    rtvs: &[D3D12_CPU_DESCRIPTOR_HANDLE],
    dsv: Option<&D3D12_CPU_DESCRIPTOR_HANDLE>,
) {
    let f: unsafe extern "system" fn(
        *mut c_void,
        u32,
        *const D3D12_CPU_DESCRIPTOR_HANDLE,
        BOOL,
        *const D3D12_CPU_DESCRIPTOR_HANDLE,
    ) = unsafe { std::mem::transmute(*cmd.vtbl().add(46)) };
    let rtv_ptr = if rtvs.is_empty() {
        ptr::null()
    } else {
        rtvs.as_ptr()
    };
    let dsv_ptr = dsv.map_or(ptr::null(), |d| d as *const _);
    unsafe { f(cmd.as_ptr(), rtvs.len() as u32, rtv_ptr, 0, dsv_ptr) };
}

pub fn cmd_end_query(cmd: &ComPtr, query_heap: &ComPtr, query_type: u32, index: u32) {
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, u32) =
        unsafe { std::mem::transmute(*cmd.vtbl().add(53)) };
    unsafe { f(cmd.as_ptr(), query_heap.as_ptr(), query_type, index) };
}

pub fn cmd_resolve_query_data(
    cmd: &ComPtr,
    query_heap: &ComPtr,
    query_type: u32,
    start_index: u32,
    num_queries: u32,
    dest_buf: &ComPtr,
    aligned_dest_offset: u64,
) {
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, u32, u32, *mut c_void, u64) =
        unsafe { std::mem::transmute(*cmd.vtbl().add(54)) };
    unsafe {
        f(
            cmd.as_ptr(),
            query_heap.as_ptr(),
            query_type,
            start_index,
            num_queries,
            dest_buf.as_ptr(),
            aligned_dest_offset,
        )
    };
}

pub fn cmd_clear_dsv(cmd: &ComPtr, dsv: D3D12_CPU_DESCRIPTOR_HANDLE, depth: f32) {
    let f: unsafe extern "system" fn(
        *mut c_void,
        D3D12_CPU_DESCRIPTOR_HANDLE,
        u32,
        f32,
        u8,
        u32,
        *const RECT,
    ) = unsafe { std::mem::transmute(*cmd.vtbl().add(47)) };
    unsafe {
        f(
            cmd.as_ptr(),
            dsv,
            D3D12_CLEAR_FLAG_DEPTH,
            depth,
            0,
            0,
            ptr::null(),
        )
    };
}

pub fn cmd_clear_rtv(cmd: &ComPtr, rtv: D3D12_CPU_DESCRIPTOR_HANDLE, color: &[f32; 4]) {
    let f: unsafe extern "system" fn(
        *mut c_void,
        D3D12_CPU_DESCRIPTOR_HANDLE,
        *const [f32; 4],
        u32,
        *const RECT,
    ) = unsafe { std::mem::transmute(*cmd.vtbl().add(48)) };
    unsafe { f(cmd.as_ptr(), rtv, color, 0, ptr::null()) };
}

pub fn cmd_execute_indirect(
    cmd: &ComPtr,
    cmd_sig: &ComPtr,
    max_command_count: u32,
    arg_buf: &ComPtr,
    arg_offset: u64,
    count_buf: Option<&ComPtr>,
    count_offset: u64,
) {
    let f: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        u32,
        *mut c_void,
        u64,
        *mut c_void,
        u64,
    ) = unsafe { std::mem::transmute(*cmd.vtbl().add(59)) };
    let cnt_ptr = count_buf.map_or(ptr::null_mut(), ComPtr::as_ptr);
    unsafe {
        f(
            cmd.as_ptr(),
            cmd_sig.as_ptr(),
            max_command_count,
            arg_buf.as_ptr(),
            arg_offset,
            cnt_ptr,
            count_offset,
        )
    };
}

pub fn blob_as_bytes(blob: &ComPtr) -> &[u8] {
    unsafe {
        let get_ptr: unsafe extern "system" fn(*mut c_void) -> *const u8 =
            std::mem::transmute(*blob.vtbl().add(3));
        let get_len: unsafe extern "system" fn(*mut c_void) -> usize =
            std::mem::transmute(*blob.vtbl().add(4));
        let ptr = get_ptr(blob.as_ptr());
        let len = get_len(blob.as_ptr());
        std::slice::from_raw_parts(ptr, len)
    }
}

pub fn compile_hlsl(
    procs: &Dx12Procs,
    source: &str,
    entry: &str,
    target: &str,
) -> Result<ComPtr, String> {
    let compile = procs
        .d3d_compile
        .ok_or_else(|| "d3dcompiler_47.dll D3DCompile unavailable".to_string())?;
    let entry_z = format!("{entry}\0");
    let target_z = format!("{target}\0");
    let mut code: *mut c_void = ptr::null_mut();
    let mut errors: *mut c_void = ptr::null_mut();
    let hr = unsafe {
        compile(
            source.as_ptr() as *const c_void,
            source.len(),
            c"layerbench_scene.hlsl".as_ptr(),
            ptr::null(),
            ptr::null(),
            entry_z.as_ptr() as *const i8,
            target_z.as_ptr() as *const i8,
            (1 << 11) | (1 << 15), // D3DCOMPILE_ENABLE_STRICTNESS | D3DCOMPILE_OPTIMIZATION_LEVEL3
            0,
            &mut code,
            &mut errors,
        )
    };
    let err_blob = unsafe { ComPtr::from_raw(errors) };
    if hr < 0 {
        let msg = err_blob
            .as_ref()
            .map(|b| String::from_utf8_lossy(blob_as_bytes(b)).to_string())
            .unwrap_or_else(|| format!("HRESULT 0x{:08X}", hr as u32));
        return Err(format!("HLSL compile error ({entry}/{target}): {msg}"));
    }
    Ok(unsafe { ComPtr::from_raw(code) }.unwrap())
}

pub fn serialize_root_signature(
    procs: &Dx12Procs,
    desc: &D3D12_ROOT_SIGNATURE_DESC,
) -> Result<ComPtr, String> {
    let mut blob: *mut c_void = ptr::null_mut();
    let mut err: *mut c_void = ptr::null_mut();
    let hr = unsafe {
        (procs.d3d12_serialize_root_signature)(
            desc,
            D3D_ROOT_SIGNATURE_VERSION_1,
            &mut blob,
            &mut err,
        )
    };
    let err_blob = unsafe { ComPtr::from_raw(err) };
    if hr < 0 {
        let msg = err_blob
            .as_ref()
            .map(|b| String::from_utf8_lossy(blob_as_bytes(b)).to_string())
            .unwrap_or_else(|| format!("HRESULT 0x{:08X}", hr as u32));
        return Err(format!("Root signature serialization failed: {msg}"));
    }
    Ok(unsafe { ComPtr::from_raw(blob) }.unwrap())
}

/// Creates a FLIP_DISCARD DXGI swap chain for a live `HWND`.
///
/// # Safety
/// `hwnd` must be a valid non-null window handle owned by the calling thread/process.
pub unsafe fn create_swap_chain_for_hwnd(
    factory: &ComPtr,
    queue: &ComPtr,
    hwnd: HWND,
    width: u32,
    height: u32,
    buffer_count: u32,
) -> Result<ComPtr, HRESULT> {
    let desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: width.max(1),
        Height: height.max(1),
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        Stereo: 0,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: buffer_count,
        Scaling: DXGI_SCALING_STRETCH,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
        AlphaMode: DXGI_ALPHA_MODE_IGNORE,
        Flags: 0,
    };
    let mut sc1: *mut c_void = ptr::null_mut();
    let f: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        HWND,
        *const DXGI_SWAP_CHAIN_DESC1,
        *const c_void,
        *mut c_void,
        *mut *mut c_void,
    ) -> HRESULT = unsafe { std::mem::transmute(*factory.vtbl().add(15)) };
    let hr = unsafe {
        f(
            factory.as_ptr(),
            queue.as_ptr(),
            hwnd,
            &desc,
            ptr::null(),
            ptr::null_mut(),
            &mut sc1,
        )
    };
    if hr < 0 {
        return Err(hr);
    }
    let sc1_ptr: ComPtr = unsafe { ComPtr::from_raw(sc1) }.unwrap();
    unsafe { sc1_ptr.query_interface::<c_void>(&IID_IDXGISWAPCHAIN3) }
}

pub fn swapchain_get_buffer(sc: &ComPtr, index: u32) -> Result<ComPtr, HRESULT> {
    let mut out: *mut c_void = ptr::null_mut();
    let f: unsafe extern "system" fn(*mut c_void, u32, *const GUID, *mut *mut c_void) -> HRESULT =
        unsafe { std::mem::transmute(*sc.vtbl().add(9)) };
    let hr = unsafe { f(sc.as_ptr(), index, &IID_ID3D12RESOURCE, &mut out) };
    if hr < 0 {
        Err(hr)
    } else {
        Ok(unsafe { ComPtr::from_raw(out) }.unwrap())
    }
}

pub fn swapchain_present(sc: &ComPtr, sync_interval: u32) -> Result<(), HRESULT> {
    let f: unsafe extern "system" fn(*mut c_void, u32, u32) -> HRESULT =
        unsafe { std::mem::transmute(*sc.vtbl().add(8)) };
    let hr = unsafe { f(sc.as_ptr(), sync_interval, 0) };
    if hr < 0 { Err(hr) } else { Ok(()) }
}

pub fn swapchain_resize_buffers(
    sc: &ComPtr,
    buffer_count: u32,
    width: u32,
    height: u32,
) -> Result<(), HRESULT> {
    let f: unsafe extern "system" fn(*mut c_void, u32, u32, u32, u32, u32) -> HRESULT =
        unsafe { std::mem::transmute(*sc.vtbl().add(13)) };
    let hr = unsafe {
        f(
            sc.as_ptr(),
            buffer_count,
            width.max(1),
            height.max(1),
            DXGI_FORMAT_R8G8B8A8_UNORM,
            0,
        )
    };
    if hr < 0 { Err(hr) } else { Ok(()) }
}

pub fn swapchain_current_back_buffer_index(sc: &ComPtr) -> u32 {
    let f: unsafe extern "system" fn(*mut c_void) -> u32 =
        unsafe { std::mem::transmute(*sc.vtbl().add(36)) };
    unsafe { f(sc.as_ptr()) }
}

/// Picks the primary hardware adapter (or falls back to WARP if none exist).
pub fn acquire_best_adapter(
    factory: &ComPtr,
) -> Result<(ComPtr, DXGI_ADAPTER_DESC1, bool), String> {
    let mut idx = 0u32;
    let mut best_sw: Option<(ComPtr, DXGI_ADAPTER_DESC1)> = None;
    while let Some(adapter) = factory_enum_adapters1(factory, idx)
        .map_err(|hr| format!("EnumAdapters1 failed: 0x{:08X}", hr as u32))?
    {
        let desc = adapter_get_desc1(&adapter)
            .map_err(|hr| format!("GetDesc1 failed: 0x{:08X}", hr as u32))?;
        if (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE) == 0 {
            return Ok((adapter, desc, false));
        }
        if best_sw.is_none() {
            best_sw = Some((adapter, desc));
        }
        idx += 1;
    }
    if let Some((adapter, desc)) = best_sw {
        return Ok((adapter, desc, true));
    }
    let warp = factory_enum_warp_adapter(factory)
        .map_err(|hr| format!("EnumWarpAdapter failed: 0x{:08X}", hr as u32))?;
    let desc = adapter_get_desc1(&warp)
        .map_err(|hr| format!("WARP GetDesc1 failed: 0x{:08X}", hr as u32))?;
    Ok((warp, desc, true))
}
