use crate::RenderError;

/// A device and queue. The window path builds its own from the surface's adapter;
/// this headless one serves tests, thumbnails and printing.
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter_info: wgpu::AdapterInfo,
}

impl Gpu {
    /// A hardware adapter, else the software fallback, else [`RenderError::NoAdapter`].
    ///
    /// Vulkan is asked alone first: enumerating every backend loads each one's driver into the
    /// process (about 150 MB on an Intel laptop) although only one of them is ever used.
    pub fn new_headless() -> Result<Self, RenderError> {
        let adapter = adapter(wgpu::Backends::VULKAN, false)
            .filter(|a| a.get_info().device_type != wgpu::DeviceType::Cpu)
            .or_else(|| adapter(wgpu::Backends::all(), false))
            .or_else(|| adapter(wgpu::Backends::all(), true))
            .ok_or(RenderError::NoAdapter)?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("iv-render"),
            required_limits: adapter.limits(),
            // small allocator blocks: the default reserves hundreds of MB ahead of use
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))
        .map_err(|e| RenderError::Device(e.to_string()))?;
        Ok(Self { device, queue, adapter_info: adapter.get_info() })
    }
}

fn adapter(backends: wgpu::Backends, software: bool) -> Option<wgpu::Adapter> {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = backends;
    pollster::block_on(wgpu::Instance::new(descriptor).request_adapter(&wgpu::RequestAdapterOptions {
        force_fallback_adapter: software,
        ..Default::default()
    }))
    .ok()
}
