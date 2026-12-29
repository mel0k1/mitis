use limine::{
    BaseRevision,
    memory_map::EntryType,
    request::{
        FramebufferRequest, HhdmRequest, MemoryMapRequest, MpRequest, RequestsEndMarker,
        RequestsStartMarker, StackSizeRequest,
    },
    response::MpResponse,
};
use spin::Once;

#[used]
#[unsafe(link_section = ".requests_start_marker")]
static REQUESTS_START: RequestsStartMarker = RequestsStartMarker::new();

#[used]
#[unsafe(link_section = ".requests_end_marker")]
static REQUESTS_END: RequestsEndMarker = RequestsEndMarker::new();

#[used]
#[unsafe(link_section = ".requests")]
static BASE_REVISION: BaseRevision = BaseRevision::new();

#[used]
#[unsafe(link_section = ".requests")]
static STACK_SIZE_REQUEST: StackSizeRequest = StackSizeRequest::new().with_size(0x10_0000);

#[used]
#[unsafe(link_section = ".requests")]
static HHDM_REQUEST: HhdmRequest = HhdmRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static MEMORY_MAP_REQUEST: MemoryMapRequest = MemoryMapRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static FRAMEBUFFER_REQUEST: FramebufferRequest = FramebufferRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static SMP_REQUEST: MpRequest = MpRequest::new();

pub const MAX_REGIONS: usize = 32;

#[derive(Clone, Copy)]
pub struct Region {
    pub base: u64,
    pub length: u64,
}

pub struct FbInfo {
    pub addr: usize,
    pub width: usize,
    pub height: usize,
    pub pitch: usize,
    pub bpp: u16,
    pub red_size: u8,
    pub red_shift: u8,
    pub green_size: u8,
    pub green_shift: u8,
    pub blue_size: u8,
    pub blue_shift: u8,
}

pub struct BootInfo {
    pub framebuffer: Option<FbInfo>,
    pub hhdm_offset: u64,
    pub regions: [Region; MAX_REGIONS],
    pub region_count: usize,
}

static INFO: Once<BootInfo> = Once::new();

fn align_up(value: u64, align: u64) -> u64 {
    (value + align - 1) & !(align - 1)
}

fn align_down(value: u64, align: u64) -> u64 {
    value & !(align - 1)
}

pub fn init() {
    let hhdm_offset = HHDM_REQUEST
        .get_response()
        .expect("limine did not answer the hhdm request")
        .offset();

    let mut regions = [Region { base: 0, length: 0 }; MAX_REGIONS];
    let mut region_count = 0usize;
    for entry in MEMORY_MAP_REQUEST
        .get_response()
        .expect("limine did not answer the memory map request")
        .entries()
    {
        if entry.entry_type != EntryType::USABLE || region_count == MAX_REGIONS {
            continue;
        }
        let base = align_up(entry.base.max(0x10_0000), 4096);
        let end = align_down(entry.base.saturating_add(entry.length), 4096);
        if end > base {
            regions[region_count] = Region {
                base,
                length: end - base,
            };
            region_count += 1;
        }
    }

    let framebuffer = FRAMEBUFFER_REQUEST
        .get_response()
        .and_then(|response| response.framebuffers().next())
        .map(|fb| FbInfo {
            addr: fb.addr() as usize,
            width: fb.width() as usize,
            height: fb.height() as usize,
            pitch: fb.pitch() as usize,
            bpp: fb.bpp(),
            red_size: fb.red_mask_size(),
            red_shift: fb.red_mask_shift(),
            green_size: fb.green_mask_size(),
            green_shift: fb.green_mask_shift(),
            blue_size: fb.blue_mask_size(),
            blue_shift: fb.blue_mask_shift(),
        });

    INFO.call_once(|| BootInfo {
        framebuffer,
        hhdm_offset,
        regions,
        region_count,
    });
}

pub fn info() -> &'static BootInfo {
    INFO.get().expect("boot info was not collected")
}

pub fn smp_response() -> Option<&'static MpResponse> {
    SMP_REQUEST.get_response()
}
