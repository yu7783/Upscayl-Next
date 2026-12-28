//! Thin layer over Vulkan: device selection, buffers, pipelines, submission.

use std::cell::RefCell;
use std::ffi::CStr;
use std::path::Path;
use std::rc::Rc;

use ash::vk;

use crate::cache_file::{CacheFile, Key};
use crate::{Error, Result};

/// Longest time to wait for one submission. Windows resets the driver after
/// about two seconds, so reaching this means that something is badly wrong,
/// but not that the GPU has stopped: it may still use everything it was given.
const TIMEOUT_NS: u64 = 60_000_000_000;

#[derive(Debug, Clone)]
pub struct GpuInfo {
    pub index: usize,
    pub name: String,
    pub vendor_id: u32,
    pub device_id: u32,
    pub kind: GpuKind,
    pub api_version: String,
    pub driver: String,
    /// 16-bit storage and arithmetic.
    pub fp16: bool,
    pub subgroup_size: u32,
    /// Smallest and largest selectable subgroup size, if it can be selected.
    pub subgroup_range: Option<(u32, u32)>,
    pub integer_dot_product: bool,
    pub cooperative_matrix: bool,
    pub max_buffer_range: u64,
    pub max_allocation: u64,
    /// Size of every memory heap and whether it is local to the GPU.
    pub heaps: Vec<(u64, bool)>,
    /// GPU-local memory that the CPU can read and write.
    pub shared_memory: bool,
    pub video_extensions: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuKind {
    Integrated,
    Discrete,
    Software,
    Other,
}

struct Instance {
    raw: ash::Instance,
    _entry: ash::Entry,
}

impl Drop for Instance {
    fn drop(&mut self) {
        unsafe { self.raw.destroy_instance(None) }
    }
}

fn create_instance() -> Result<Instance> {
    let entry =
        unsafe { ash::Entry::load() }.map_err(|error| Error::NoVulkan(error.to_string()))?;
    let app = vk::ApplicationInfo::default()
        .application_name(c"Upscayl-Next")
        .api_version(vk::API_VERSION_1_3);
    let info = vk::InstanceCreateInfo::default().application_info(&app);
    let raw = unsafe { entry.create_instance(&info, None) }
        .map_err(|code| Error::NoVulkan(code.to_string()))?;
    Ok(Instance { raw, _entry: entry })
}

fn text(chars: &[std::ffi::c_char]) -> String {
    let bytes: Vec<u8> = chars
        .iter()
        .map(|&c| c as u8)
        .take_while(|&c| c != 0)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn describe(instance: &ash::Instance, device: vk::PhysicalDevice, index: usize) -> GpuInfo {
    let extensions: Vec<String> = unsafe { instance.enumerate_device_extension_properties(device) }
        .unwrap_or_default()
        .iter()
        .map(|extension| text(&extension.extension_name))
        .collect();
    let base = unsafe { instance.get_physical_device_properties(device) };
    let since = |minor| base.api_version >= vk::make_api_version(0, 1, minor, 0);
    let has = |name: &CStr| extensions.iter().any(|e| e.as_bytes() == name.to_bytes());

    // Structures of extensions may only be passed when the device knows them.
    let has_driver = since(2) || has(ash::khr::driver_properties::NAME);
    let has_float16 = since(2) || has(ash::khr::shader_float16_int8::NAME);
    let has_size_control = since(3) || has(ash::ext::subgroup_size_control::NAME);
    let has_dot = since(3) || has(ash::khr::shader_integer_dot_product::NAME);
    let has_matrix = has(ash::khr::cooperative_matrix::NAME);

    let mut subgroup = vk::PhysicalDeviceSubgroupProperties::default();
    let mut limits = vk::PhysicalDeviceMaintenance3Properties::default();
    let mut driver = vk::PhysicalDeviceDriverProperties::default();
    let mut sizes = vk::PhysicalDeviceSubgroupSizeControlProperties::default();
    let mut properties = vk::PhysicalDeviceProperties2::default()
        .push_next(&mut subgroup)
        .push_next(&mut limits);
    if has_driver {
        properties = properties.push_next(&mut driver);
    }
    if has_size_control {
        properties = properties.push_next(&mut sizes);
    }
    unsafe { instance.get_physical_device_properties2(device, &mut properties) };

    let mut storage = vk::PhysicalDevice16BitStorageFeatures::default();
    let mut float16 = vk::PhysicalDeviceShaderFloat16Int8Features::default();
    let mut dot = vk::PhysicalDeviceShaderIntegerDotProductFeatures::default();
    let mut matrix = vk::PhysicalDeviceCooperativeMatrixFeaturesKHR::default();
    let mut features = vk::PhysicalDeviceFeatures2::default().push_next(&mut storage);
    if has_float16 {
        features = features.push_next(&mut float16);
    }
    if has_dot {
        features = features.push_next(&mut dot);
    }
    if has_matrix {
        features = features.push_next(&mut matrix);
    }
    unsafe { instance.get_physical_device_features2(device, &mut features) };

    let memory = unsafe { instance.get_physical_device_memory_properties(device) };
    let shared = vk::MemoryPropertyFlags::DEVICE_LOCAL | vk::MemoryPropertyFlags::HOST_VISIBLE;
    let version = base.api_version;
    GpuInfo {
        index,
        name: text(&base.device_name),
        vendor_id: base.vendor_id,
        device_id: base.device_id,
        kind: match base.device_type {
            vk::PhysicalDeviceType::INTEGRATED_GPU => GpuKind::Integrated,
            vk::PhysicalDeviceType::DISCRETE_GPU => GpuKind::Discrete,
            vk::PhysicalDeviceType::CPU => GpuKind::Software,
            _ => GpuKind::Other,
        },
        api_version: format!(
            "{}.{}.{}",
            vk::api_version_major(version),
            vk::api_version_minor(version),
            vk::api_version_patch(version)
        ),
        driver: if has_driver {
            format!(
                "{} {}",
                text(&driver.driver_name),
                text(&driver.driver_info)
            )
        } else {
            format!("{:#x}", base.driver_version)
        },
        fp16: storage.storage_buffer16_bit_access != 0 && float16.shader_float16 != 0,
        subgroup_size: subgroup.subgroup_size,
        subgroup_range: has_size_control
            .then_some((sizes.min_subgroup_size, sizes.max_subgroup_size)),
        integer_dot_product: dot.shader_integer_dot_product != 0,
        cooperative_matrix: matrix.cooperative_matrix != 0,
        max_buffer_range: u64::from(base.limits.max_storage_buffer_range),
        max_allocation: limits.max_memory_allocation_size,
        heaps: memory.memory_heaps[..memory.memory_heap_count as usize]
            .iter()
            .map(|heap| {
                let local = heap.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL);
                (heap.size, local)
            })
            .collect(),
        shared_memory: memory.memory_types[..memory.memory_type_count as usize]
            .iter()
            .any(|kind| kind.property_flags.contains(shared)),
        video_extensions: extensions
            .into_iter()
            .filter(|name| name.contains("_video_"))
            .collect(),
    }
}

/// All GPUs, in the order of the `-g` option of upscayl-bin.
pub fn list() -> Result<Vec<GpuInfo>> {
    let instance = create_instance()?;
    let devices = unsafe { instance.raw.enumerate_physical_devices() }?;
    Ok(devices
        .iter()
        .enumerate()
        .map(|(index, &device)| describe(&instance.raw, device, index))
        .collect())
}

/// The fastest kind of GPU first. A software driver is only a last resort.
pub fn default_gpu(gpus: &[GpuInfo]) -> Option<usize> {
    gpus.iter()
        .min_by_key(|gpu| match gpu.kind {
            GpuKind::Discrete => 0,
            GpuKind::Integrated => 1,
            GpuKind::Other => 2,
            GpuKind::Software => 3,
        })
        .map(|gpu| gpu.index)
}

struct Device {
    raw: ash::Device,
    queue: vk::Queue,
    commands: vk::CommandPool,
    set_layout: vk::DescriptorSetLayout,
    pipeline_layout: vk::PipelineLayout,
    cache: vk::PipelineCache,
    /// Where `cache` is kept between runs, if the caller wants that.
    cache_file: Option<CacheFile>,
    memory: vk::PhysicalDeviceMemoryProperties,
    /// Nanoseconds per timestamp tick; 0 without timestamps.
    timestamp_period: f32,
    max_group_size: u32,
    /// The first reset or timeout. No work is accepted after it.
    failure: RefCell<Option<Failure>>,
    /// Results that the next fence waits report instead of waiting, last first.
    #[cfg(test)]
    faults: RefCell<Vec<vk::Result>>,
    /// The same for the next submissions, which then do not happen.
    #[cfg(test)]
    submit_faults: RefCell<Vec<vk::Result>>,
    /// Only taken to leak it, together with the loaded library.
    instance: Option<Instance>,
}

struct Failure {
    /// The driver gave the device up. Otherwise the GPU may still be working.
    lost: bool,
    place: String,
}

impl Failure {
    fn error(&self) -> Error {
        if self.lost {
            Error::DeviceLost(self.place.clone())
        } else {
            Error::Timeout(self.place.clone())
        }
    }
}

impl Device {
    fn check(&self) -> Result<()> {
        match &*self.failure.borrow() {
            Some(failure) => Err(failure.error()),
            None => Ok(()),
        }
    }

    /// Remember a failure, unless there was one before, and return the first.
    fn fail(&self, lost: bool, place: &str) -> Error {
        self.failure
            .borrow_mut()
            .get_or_insert_with(|| Failure {
                lost,
                place: place.to_owned(),
            })
            .error()
    }

    /// Whether the GPU may still be working with no way to find out. Destroying
    /// or freeing anything is then undefined behaviour, and waiting for the
    /// device could block forever, so every object is left alone.
    fn leaks(&self) -> bool {
        matches!(*self.failure.borrow(), Some(Failure { lost: false, .. }))
    }

    fn wait_for(&self, fence: vk::Fence) -> ash::prelude::VkResult<()> {
        #[cfg(test)]
        if let Some(code) = self.faults.borrow_mut().pop() {
            return Err(code);
        }
        unsafe { self.raw.wait_for_fences(&[fence], true, TIMEOUT_NS) }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        if self.leaks() {
            std::mem::forget(self.instance.take());
            return;
        }
        unsafe {
            let _ = self.raw.device_wait_idle();
            self.raw.destroy_pipeline_cache(self.cache, None);
            self.raw.destroy_pipeline_layout(self.pipeline_layout, None);
            self.raw
                .destroy_descriptor_set_layout(self.set_layout, None);
            self.raw.destroy_command_pool(self.commands, None);
            self.raw.destroy_device(None);
        }
    }
}

/// Every shader has these bindings and up to this many bytes of parameters.
pub const BINDINGS: usize = 4;
pub const PUSH_BYTES: u32 = 64;

/// An opened GPU. Clones share the device. Queues and command pools allow only
/// one thread at a time, so everything stays on the thread that opened it.
#[derive(Clone)]
pub struct Gpu {
    device: Rc<Device>,
    pub info: GpuInfo,
}

impl Gpu {
    pub fn open(index: usize) -> Result<Gpu> {
        Gpu::open_with(index, None)
    }

    /// Like `open`, but compiled pipelines are kept in this file for the next
    /// process. A file that cannot be used or written is not an error.
    pub fn open_cached(index: usize, pipeline_cache: &Path) -> Result<Gpu> {
        Gpu::open_with(index, Some(pipeline_cache))
    }

    fn open_with(index: usize, pipeline_cache: Option<&Path>) -> Result<Gpu> {
        let instance = create_instance()?;
        let physical = *unsafe { instance.raw.enumerate_physical_devices() }?
            .get(index)
            .ok_or_else(|| Error::NoVulkan(format!("there is no GPU {index}")))?;
        let info = describe(&instance.raw, physical, index);

        let families = unsafe {
            instance
                .raw
                .get_physical_device_queue_family_properties(physical)
        };
        // Without graphics: a separate queue keeps the desktop responsive.
        let compute = |family: &vk::QueueFamilyProperties| {
            family.queue_flags.contains(vk::QueueFlags::COMPUTE)
        };
        let family = families
            .iter()
            .position(|f| compute(f) && !f.queue_flags.contains(vk::QueueFlags::GRAPHICS))
            .or_else(|| families.iter().position(compute))
            .ok_or_else(|| Error::NoVulkan("the GPU has no compute queue".into()))?;

        let queues = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(family as u32)
            .queue_priorities(&[1.0])];
        let mut storage =
            vk::PhysicalDevice16BitStorageFeatures::default().storage_buffer16_bit_access(true);
        let mut float16 =
            vk::PhysicalDeviceShaderFloat16Int8Features::default().shader_float16(true);
        let mut create = vk::DeviceCreateInfo::default().queue_create_infos(&queues);
        let base = unsafe { instance.raw.get_physical_device_properties(physical) };
        let float16_extension = [ash::khr::shader_float16_int8::NAME.as_ptr()];
        if info.fp16 {
            create = create.push_next(&mut storage).push_next(&mut float16);
            if base.api_version < vk::API_VERSION_1_2 {
                create = create.enabled_extension_names(&float16_extension);
            }
        }
        let raw = unsafe { instance.raw.create_device(physical, &create, None) }?;

        // Destroyed together with the device if one of the next steps fails.
        let mut device = Device {
            queue: unsafe { raw.get_device_queue(family as u32, 0) },
            commands: vk::CommandPool::null(),
            set_layout: vk::DescriptorSetLayout::null(),
            pipeline_layout: vk::PipelineLayout::null(),
            cache: vk::PipelineCache::null(),
            cache_file: pipeline_cache.map(|path| {
                let key = Key {
                    vendor_id: base.vendor_id,
                    device_id: base.device_id,
                    driver_version: base.driver_version,
                    uuid: base.pipeline_cache_uuid,
                };
                CacheFile::new(path, key)
            }),
            memory: unsafe { instance.raw.get_physical_device_memory_properties(physical) },
            timestamp_period: if families[family].timestamp_valid_bits == 64 {
                base.limits.timestamp_period
            } else {
                0.0
            },
            max_group_size: base.limits.max_compute_work_group_invocations,
            raw,
            failure: RefCell::new(None),
            #[cfg(test)]
            faults: RefCell::new(Vec::new()),
            #[cfg(test)]
            submit_faults: RefCell::new(Vec::new()),
            instance: Some(instance),
        };
        let raw = &device.raw;
        unsafe {
            device.commands = raw.create_command_pool(
                &vk::CommandPoolCreateInfo::default().queue_family_index(family as u32),
                None,
            )?;
            let bindings: Vec<_> = (0..BINDINGS as u32)
                .map(|binding| {
                    vk::DescriptorSetLayoutBinding::default()
                        .binding(binding)
                        .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                        .descriptor_count(1)
                        .stage_flags(vk::ShaderStageFlags::COMPUTE)
                })
                .collect();
            device.set_layout = raw.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                None,
            )?;
            let push = [vk::PushConstantRange::default()
                .stage_flags(vk::ShaderStageFlags::COMPUTE)
                .size(PUSH_BYTES)];
            let layouts = [device.set_layout];
            device.pipeline_layout = raw.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&layouts)
                    .push_constant_ranges(&push),
                None,
            )?;
            let empty = vk::PipelineCacheCreateInfo::default();
            let saved = device.cache_file.as_ref().and_then(CacheFile::load);
            // A driver that rejects the data starts from nothing.
            let loaded = saved.and_then(|data| {
                raw.create_pipeline_cache(&empty.initial_data(&data), None)
                    .ok()
            });
            device.cache = match loaded {
                Some(cache) => cache,
                None => raw.create_pipeline_cache(&empty, None)?,
            };
        }
        Ok(Gpu {
            device: Rc::new(device),
            info,
        })
    }

    /// Fails once the driver was reset or a wait timed out, with that error.
    pub(crate) fn check(&self) -> Result<()> {
        self.device.check()
    }

    pub fn max_group_size(&self) -> u32 {
        self.device.max_group_size
    }

    /// Write new pipelines to the cache file, if there is one. Failures are
    /// ignored: the next process then only has to compile again.
    pub(crate) fn save_pipeline_cache(&self) {
        let Some(file) = &self.device.cache_file else {
            return;
        };
        let data = unsafe { self.device.raw.get_pipeline_cache_data(self.device.cache) };
        if let Ok(data) = data {
            file.save(data);
        }
    }

    /// Memory that only the GPU uses. Its content is undefined at first.
    pub fn local_buffer(&self, bytes: u64) -> Result<Buffer> {
        let local = vk::MemoryPropertyFlags::DEVICE_LOCAL;
        let any = vk::MemoryPropertyFlags::empty();
        match self.info.kind {
            // Would be slower than smaller tiles.
            GpuKind::Discrete => self.buffer(bytes, &[local], false),
            // All memory is the same RAM, but the local part is often tiny.
            _ => self.buffer(bytes, &[local, any], false),
        }
    }

    /// Memory that the CPU writes and the GPU reads, on the GPU if possible.
    pub fn upload_buffer(&self, bytes: u64) -> Result<Buffer> {
        Ok(self.upload_buffers(&[bytes])?.remove(0))
    }

    /// Like `upload_buffer` for many buffers, which share one allocation:
    /// allocating is slow compared with filling small buffers.
    pub fn upload_buffers(&self, sizes: &[u64]) -> Result<Vec<Buffer>> {
        let visible =
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        self.buffers(
            sizes,
            &[visible | vk::MemoryPropertyFlags::DEVICE_LOCAL, visible],
            true,
        )
    }

    /// Memory that the GPU writes and the CPU reads.
    pub fn download_buffer(&self, bytes: u64) -> Result<Buffer> {
        let visible =
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        self.buffer(
            bytes,
            &[visible | vk::MemoryPropertyFlags::HOST_CACHED, visible],
            true,
        )
    }

    fn buffer(&self, bytes: u64, kinds: &[vk::MemoryPropertyFlags], map: bool) -> Result<Buffer> {
        Ok(self.buffers(&[bytes], kinds, map)?.remove(0))
    }

    /// Buffers next to each other in one allocation. `kinds` lists the wanted
    /// memory properties, the best first.
    fn buffers(
        &self,
        sizes: &[u64],
        kinds: &[vk::MemoryPropertyFlags],
        map: bool,
    ) -> Result<Vec<Buffer>> {
        self.check()?;
        if sizes.is_empty() {
            return Ok(Vec::new());
        }
        let raw = &self.device.raw;
        let info = vk::BufferCreateInfo::default().usage(
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_SRC
                | vk::BufferUsageFlags::TRANSFER_DST,
        );
        let mut buffers = Vec::with_capacity(sizes.len());
        let mut offsets = Vec::with_capacity(sizes.len());
        let (mut total, mut allowed) = (0u64, u32::MAX);
        for &bytes in sizes {
            let bytes = bytes.max(16);
            if bytes > self.info.max_buffer_range {
                return Err(Error::OutOfMemory);
            }
            let info = info.size(bytes);
            let buffer = Buffer {
                raw: unsafe { raw.create_buffer(&info, None) }?,
                memory: None,
                mapped: std::ptr::null_mut(),
                bytes,
                device: self.device.clone(),
            };
            let needs = unsafe { raw.get_buffer_memory_requirements(buffer.raw) };
            let offset = total.next_multiple_of(needs.alignment);
            offsets.push(offset);
            total = offset + needs.size;
            allowed &= needs.memory_type_bits;
            buffers.push(buffer);
        }
        if total > self.info.max_allocation {
            return Err(Error::OutOfMemory);
        }
        let types =
            &self.device.memory.memory_types[..self.device.memory.memory_type_count as usize];
        // A full heap is not the end: another type may use another heap.
        let mut result = Err(Error::OutOfMemory);
        'search: for wanted in kinds {
            for (index, kind) in types.iter().enumerate() {
                if allowed & (1 << index) == 0 || !kind.property_flags.contains(*wanted) {
                    continue;
                }
                let allocate = vk::MemoryAllocateInfo::default()
                    .allocation_size(total)
                    .memory_type_index(index as u32);
                match unsafe { raw.allocate_memory(&allocate, None) } {
                    Ok(memory) => {
                        result = Ok(memory);
                        break 'search;
                    }
                    Err(code) => result = Err(code.into()),
                }
            }
        }
        let memory = Rc::new(Memory {
            raw: result?,
            device: self.device.clone(),
        });
        let mapped: *mut u8 = if map {
            let flags = vk::MemoryMapFlags::empty();
            unsafe { raw.map_memory(memory.raw, 0, vk::WHOLE_SIZE, flags) }?.cast()
        } else {
            std::ptr::null_mut()
        };
        for (buffer, &offset) in buffers.iter_mut().zip(&offsets) {
            unsafe { raw.bind_buffer_memory(buffer.raw, memory.raw, offset) }?;
            if map {
                buffer.mapped = unsafe { mapped.add(offset as usize) };
            }
            buffer.memory = Some(memory.clone());
        }
        Ok(buffers)
    }

    /// `constants` are the specialization constants 0, 1, 2, ...
    pub fn pipeline(&self, spirv: &[u8], constants: &[u32]) -> Result<Pipeline> {
        let raw = compile(
            &self.device.raw,
            self.device.pipeline_layout,
            self.device.cache,
            spirv,
            constants,
        )?;
        Ok(Pipeline {
            raw,
            device: self.device.clone(),
        })
    }

    /// Several pipelines at once, each compiled on its own thread: without a
    /// cache, compiling is most of the time that a model takes to load.
    pub(crate) fn pipelines(&self, wanted: &[(&[u8], Vec<u32>)]) -> Result<Vec<Pipeline>> {
        // The handles may be used by several threads, unlike `Rc<Device>`.
        let device = &self.device.raw;
        let (layout, cache) = (self.device.pipeline_layout, self.device.cache);
        let results: Vec<Result<vk::Pipeline>> = std::thread::scope(|scope| {
            let threads: Vec<_> = wanted
                .iter()
                .map(|(spirv, constants)| {
                    scope.spawn(move || compile(device, layout, cache, spirv, constants))
                })
                .collect();
            threads
                .into_iter()
                .map(|thread| thread.join().expect("compiling does not panic"))
                .collect()
        });
        // All are wrapped before the first error returns, so that none leaks.
        let pipelines: Vec<Result<Pipeline>> = results
            .into_iter()
            .map(|result| {
                result.map(|raw| Pipeline {
                    raw,
                    device: self.device.clone(),
                })
            })
            .collect();
        pipelines.into_iter().collect()
    }

    /// One descriptor set per entry. Missing buffers repeat the first one, as
    /// every binding needs a valid buffer.
    pub fn bindings(&self, sets: &[Vec<&Buffer>]) -> Result<Bindings> {
        let raw = &self.device.raw;
        let count = sets.len().max(1) as u32;
        let sizes = [vk::DescriptorPoolSize::default()
            .ty(vk::DescriptorType::STORAGE_BUFFER)
            .descriptor_count(count * BINDINGS as u32)];
        let info = vk::DescriptorPoolCreateInfo::default()
            .max_sets(count)
            .pool_sizes(&sizes);
        let mut bindings = Bindings {
            pool: unsafe { raw.create_descriptor_pool(&info, None) }?,
            sets: Vec::new(),
            device: self.device.clone(),
        };
        if sets.is_empty() {
            return Ok(bindings);
        }
        let layouts = vec![self.device.set_layout; sets.len()];
        let info = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(bindings.pool)
            .set_layouts(&layouts);
        bindings.sets = unsafe { raw.allocate_descriptor_sets(&info) }?;
        for (&set, buffers) in bindings.sets.iter().zip(sets) {
            let infos: Vec<_> = (0..BINDINGS)
                .map(|slot| {
                    let buffer = buffers.get(slot).unwrap_or(&buffers[0]);
                    vk::DescriptorBufferInfo::default()
                        .buffer(buffer.raw)
                        .range(vk::WHOLE_SIZE)
                })
                .collect();
            let write = vk::WriteDescriptorSet::default()
                .dst_set(set)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .buffer_info(&infos);
            unsafe { raw.update_descriptor_sets(&[write], &[]) };
        }
        Ok(bindings)
    }

    /// Record commands that can be submitted many times. `name` says in errors
    /// which work was waited for when a reset or a timeout was noticed.
    pub fn record(
        &self,
        name: impl Into<String>,
        build: impl FnOnce(&Recorder),
    ) -> Result<Recording> {
        self.check()?;
        let raw = &self.device.raw;
        let info = vk::CommandBufferAllocateInfo::default()
            .command_pool(self.device.commands)
            .command_buffer_count(1);
        let mut recording = Recording {
            commands: unsafe { raw.allocate_command_buffers(&info) }?[0],
            queries: vk::QueryPool::null(),
            fence: vk::Fence::null(),
            pending: false,
            name: name.into(),
            device: self.device.clone(),
        };
        unsafe {
            recording.fence = raw.create_fence(&vk::FenceCreateInfo::default(), None)?;
            recording.queries = raw.create_query_pool(
                &vk::QueryPoolCreateInfo::default()
                    .query_type(vk::QueryType::TIMESTAMP)
                    .query_count(2),
                None,
            )?;
            raw.begin_command_buffer(recording.commands, &vk::CommandBufferBeginInfo::default())?;
            let timed = self.device.timestamp_period > 0.0;
            if timed {
                raw.cmd_reset_query_pool(recording.commands, recording.queries, 0, 2);
                raw.cmd_write_timestamp(
                    recording.commands,
                    vk::PipelineStageFlags::TOP_OF_PIPE,
                    recording.queries,
                    0,
                );
            }
            let recorder = Recorder {
                commands: recording.commands,
                device: &self.device,
            };
            // Also waits for the submission before this one.
            recorder.barrier();
            build(&recorder);
            recorder.barrier();
            if timed {
                raw.cmd_write_timestamp(
                    recording.commands,
                    vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                    recording.queries,
                    1,
                );
            }
            raw.end_command_buffer(recording.commands)?;
        }
        Ok(recording)
    }
}

fn compile(
    raw: &ash::Device,
    layout: vk::PipelineLayout,
    cache: vk::PipelineCache,
    spirv: &[u8],
    constants: &[u32],
) -> Result<vk::Pipeline> {
    let code = ash::util::read_spv(&mut std::io::Cursor::new(spirv))?;
    let entries: Vec<_> = (0..constants.len() as u32)
        .map(|id| {
            vk::SpecializationMapEntry::default()
                .constant_id(id)
                .offset(id * 4)
                .size(4)
        })
        .collect();
    let specialization = vk::SpecializationInfo::default()
        .map_entries(&entries)
        .data(bytemuck::cast_slice(constants));
    unsafe {
        let module =
            raw.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&code), None)?;
        let stage = vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::COMPUTE)
            .module(module)
            .name(c"main")
            .specialization_info(&specialization);
        let info = [vk::ComputePipelineCreateInfo::default()
            .stage(stage)
            .layout(layout)];
        let result = raw.create_compute_pipelines(cache, &info, None);
        raw.destroy_shader_module(module, None);
        Ok(result.map_err(|(_, code)| code)?[0])
    }
}

/// One allocation, freed after the last buffer in it.
struct Memory {
    raw: vk::DeviceMemory,
    device: Rc<Device>,
}

impl Drop for Memory {
    fn drop(&mut self) {
        if self.device.leaks() {
            return;
        }
        unsafe { self.device.raw.free_memory(self.raw, None) }
    }
}

pub struct Buffer {
    raw: vk::Buffer,
    /// Only missing while the buffer is being made.
    memory: Option<Rc<Memory>>,
    mapped: *mut u8,
    pub bytes: u64,
    device: Rc<Device>,
}

impl Buffer {
    /// Copy `bytes` to the start of a buffer that others hold too, such as the
    /// weights of a model that plans are bound to.
    ///
    /// # Safety
    /// The GPU must not be reading the buffer, and no slice of it may be in use.
    pub(crate) unsafe fn overwrite(&self, bytes: &[u8]) {
        assert!(!self.mapped.is_null(), "the buffer is not mapped");
        assert!(bytes.len() as u64 <= self.bytes, "the buffer is too small");
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.mapped, bytes.len()) }
    }

    /// The CPU's view of an upload or download buffer. No submission that uses
    /// the buffer may be running.
    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        assert!(!self.mapped.is_null(), "the buffer is not mapped");
        unsafe { std::slice::from_raw_parts_mut(self.mapped, self.bytes as usize) }
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        if self.device.leaks() {
            return;
        }
        // The buffer goes before its memory, which is dropped after this.
        unsafe { self.device.raw.destroy_buffer(self.raw, None) }
        self.memory = None;
    }
}

pub struct Pipeline {
    raw: vk::Pipeline,
    device: Rc<Device>,
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        if self.device.leaks() {
            return;
        }
        unsafe { self.device.raw.destroy_pipeline(self.raw, None) }
    }
}

pub struct Bindings {
    pool: vk::DescriptorPool,
    sets: Vec<vk::DescriptorSet>,
    device: Rc<Device>,
}

impl Drop for Bindings {
    fn drop(&mut self) {
        if self.device.leaks() {
            return;
        }
        unsafe { self.device.raw.destroy_descriptor_pool(self.pool, None) }
    }
}

pub struct Recorder<'a> {
    commands: vk::CommandBuffer,
    device: &'a Device,
}

impl Recorder<'_> {
    pub fn dispatch(
        &self,
        pipeline: &Pipeline,
        bindings: &Bindings,
        set: usize,
        push: &[u8],
        groups: [u32; 3],
    ) {
        assert!(push.len() <= PUSH_BYTES as usize);
        let raw = &self.device.raw;
        unsafe {
            raw.cmd_bind_pipeline(self.commands, vk::PipelineBindPoint::COMPUTE, pipeline.raw);
            raw.cmd_bind_descriptor_sets(
                self.commands,
                vk::PipelineBindPoint::COMPUTE,
                self.device.pipeline_layout,
                0,
                &[bindings.sets[set]],
                &[],
            );
            raw.cmd_push_constants(
                self.commands,
                self.device.pipeline_layout,
                vk::ShaderStageFlags::COMPUTE,
                0,
                push,
            );
            raw.cmd_dispatch(self.commands, groups[0], groups[1], groups[2]);
        }
    }

    pub fn clear(&self, buffer: &Buffer) {
        unsafe {
            self.device
                .raw
                .cmd_fill_buffer(self.commands, buffer.raw, 0, vk::WHOLE_SIZE, 0)
        }
    }

    /// Everything after this sees everything that was written before.
    pub fn barrier(&self) {
        let stages = vk::PipelineStageFlags::COMPUTE_SHADER
            | vk::PipelineStageFlags::TRANSFER
            | vk::PipelineStageFlags::HOST;
        let writes = vk::AccessFlags::SHADER_WRITE
            | vk::AccessFlags::TRANSFER_WRITE
            | vk::AccessFlags::HOST_WRITE;
        let reads = vk::AccessFlags::SHADER_READ
            | vk::AccessFlags::TRANSFER_READ
            | vk::AccessFlags::HOST_READ;
        let barrier = [vk::MemoryBarrier::default()
            .src_access_mask(writes)
            .dst_access_mask(reads | writes)];
        unsafe {
            self.device.raw.cmd_pipeline_barrier(
                self.commands,
                stages,
                stages,
                vk::DependencyFlags::empty(),
                &barrier,
                &[],
                &[],
            )
        }
    }
}

/// Commands that are ready to run.
pub struct Recording {
    commands: vk::CommandBuffer,
    queries: vk::QueryPool,
    fence: vk::Fence,
    pending: bool,
    name: String,
    device: Rc<Device>,
}

impl Recording {
    pub fn submit(&mut self) -> Result<()> {
        self.device.check()?;
        self.wait()?;
        #[cfg(test)]
        if let Some(code) = self.device.submit_faults.borrow_mut().pop() {
            return Err(code.into());
        }
        let commands = [self.commands];
        let info = [vk::SubmitInfo::default().command_buffers(&commands)];
        unsafe {
            self.device.raw.reset_fences(&[self.fence])?;
            let queue = self.device.queue;
            match self.device.raw.queue_submit(queue, &info, self.fence) {
                Err(vk::Result::ERROR_DEVICE_LOST) => {
                    return Err(self.device.fail(true, &self.name));
                }
                result => result?,
            }
        }
        self.pending = true;
        Ok(())
    }

    pub fn wait(&mut self) -> Result<()> {
        if !self.pending {
            return Ok(());
        }
        self.device.check()?;
        // Other errors do not say whether the GPU has finished, so the wait is
        // retried once. It must not return such an error: the caller would take
        // it for harmless, although the GPU may still be working.
        let result = self.device.wait_for(self.fence).or_else(|code| match code {
            vk::Result::TIMEOUT | vk::Result::ERROR_DEVICE_LOST => Err(code),
            _ => self.device.wait_for(self.fence),
        });
        match result {
            Ok(()) => {
                self.pending = false;
                Ok(())
            }
            Err(code) => {
                let lost = code == vk::Result::ERROR_DEVICE_LOST;
                Err(self.device.fail(lost, &self.name))
            }
        }
    }

    /// Make sure that the GPU is done with the recording, or that the device
    /// knows that it cannot tell. For where an error is already on its way.
    pub(crate) fn settle(&mut self) {
        let _ = self.wait();
    }

    /// GPU time of the last run in seconds, if the GPU can measure it.
    pub fn seconds(&self) -> Option<f64> {
        if self.device.timestamp_period <= 0.0 || self.pending {
            return None;
        }
        let mut ticks = [0u64; 2];
        unsafe {
            self.device.raw.get_query_pool_results(
                self.queries,
                0,
                &mut ticks,
                vk::QueryResultFlags::TYPE_64,
            )
        }
        .ok()?;
        let elapsed = ticks[1].checked_sub(ticks[0])? as f64;
        Some(elapsed * f64::from(self.device.timestamp_period) * 1e-9)
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.settle();
        if self.device.leaks() {
            return;
        }
        unsafe {
            let raw = &self.device.raw;
            raw.destroy_query_pool(self.queries, None);
            raw.destroy_fence(self.fence, None);
            raw.free_command_buffers(self.device.commands, &[self.commands]);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::shaders;

    pub(crate) fn open() -> Gpu {
        let gpus = list().expect("a Vulkan driver, for example mesa-vulkan-drivers");
        Gpu::open(default_gpu(&gpus).expect("a GPU")).unwrap()
    }

    /// Everything that one light submission uses, in the order of dropping.
    struct Work {
        first: Recording,
        second: Recording,
        _bindings: Bindings,
        _pipeline: Pipeline,
        _local: Buffer,
        _upload: Buffer,
    }

    fn work(gpu: &Gpu) -> Work {
        let local = gpu.local_buffer(1024).unwrap();
        let upload = gpu.upload_buffer(64).unwrap();
        let bindings = gpu.bindings(&[vec![&local]]).unwrap();
        let pipeline = gpu.pipeline(shaders::PEAK[1], &[16]).unwrap();
        let record = |name: &str| {
            let push = 0.5f32.to_le_bytes();
            gpu.record(name, |recorder| {
                recorder.dispatch(&pipeline, &bindings, 0, &push, [1, 1, 1])
            })
            .unwrap()
        };
        Work {
            first: record("pass 1 of 2"),
            second: record("pass 2 of 2"),
            _bindings: bindings,
            _pipeline: pipeline,
            _local: local,
            _upload: upload,
        }
    }

    /// Faults for the next waits, the first one first.
    pub(crate) fn inject(gpu: &Gpu, codes: &[vk::Result]) {
        gpu.device
            .faults
            .borrow_mut()
            .extend(codes.iter().rev().copied());
    }

    /// Let the next submission fail.
    pub(crate) fn inject_submit(gpu: &Gpu, code: vk::Result) {
        gpu.device.submit_faults.borrow_mut().push(code);
    }

    /// Whether every injected wait fault has happened.
    pub(crate) fn all_waited(gpu: &Gpu) -> bool {
        gpu.device.faults.borrow().is_empty()
    }

    /// Wait without the engine: a fault leaves the real work running.
    fn finish(raw: &ash::Device, fence: vk::Fence) {
        unsafe { raw.wait_for_fences(&[fence], true, 10_000_000_000) }.unwrap();
    }

    /// Every way to give the GPU more work fails as the first failure did.
    fn refuses(gpu: &Gpu, work: &mut Work, expected: &str) {
        let errors = [
            work.first.wait().err(),
            work.first.submit().err(),
            work.second.submit().err(),
            gpu.record("more", |_| {}).err(),
            gpu.local_buffer(16).err(),
            gpu.upload_buffer(16).err(),
            gpu.download_buffer(16).err(),
            gpu.upload_buffers(&[]).err(),
            gpu.check().err(),
        ];
        for error in errors {
            assert_eq!(error.expect("an error").to_string(), expected);
        }
    }

    #[test]
    fn a_timeout_stops_the_device_and_leaks_everything() {
        let gpu = open();
        let mut work = work(&gpu);
        let (raw, fence) = (gpu.device.raw.clone(), work.first.fence);
        inject(&gpu, &[vk::Result::TIMEOUT]);
        work.first.submit().unwrap();
        let error = work.first.wait().unwrap_err();
        assert!(matches!(error, Error::Timeout(_)), "{error:?}");
        assert_eq!(error.place(), Some("pass 1 of 2"));
        refuses(&gpu, &mut work, &error.to_string());
        assert!(gpu.device.leaks());
        drop(work);
        drop(gpu);
        // Still there, and the work that nobody waited for ends.
        finish(&raw, fence);
    }

    #[test]
    fn a_lost_device_stops_but_is_cleaned_up() {
        let gpu = open();
        let mut work = work(&gpu);
        let (raw, fence) = (gpu.device.raw.clone(), work.first.fence);
        inject(&gpu, &[vk::Result::ERROR_DEVICE_LOST]);
        work.first.submit().unwrap();
        let error = work.first.wait().unwrap_err();
        assert!(matches!(error, Error::DeviceLost(_)), "{error:?}");
        assert_eq!(error.place(), Some("pass 1 of 2"));
        refuses(&gpu, &mut work, &error.to_string());
        assert!(!gpu.device.leaks());
        // The device is not really lost, so destroying has to wait.
        finish(&raw, fence);
        drop(work);
        drop(gpu);
    }

    #[test]
    fn a_wait_that_fails_once_is_retried() {
        let gpu = open();
        let mut work = work(&gpu);
        inject(&gpu, &[vk::Result::ERROR_OUT_OF_HOST_MEMORY]);
        work.first.submit().unwrap();
        work.first.wait().unwrap();
        assert!(all_waited(&gpu));
        gpu.check().unwrap();
    }

    #[test]
    fn a_wait_that_keeps_failing_leaks_everything() {
        let gpu = open();
        let mut work = work(&gpu);
        let (raw, fence) = (gpu.device.raw.clone(), work.first.fence);
        // Not `OutOfMemory`, which callers answer by going on.
        inject(&gpu, &[vk::Result::ERROR_OUT_OF_HOST_MEMORY; 2]);
        work.first.submit().unwrap();
        let error = work.first.wait().unwrap_err();
        assert!(matches!(error, Error::Timeout(_)), "{error:?}");
        assert_eq!(error.place(), Some("pass 1 of 2"));
        assert!(gpu.device.leaks());
        drop(work);
        drop(gpu);
        finish(&raw, fence);
    }

    #[test]
    fn dropping_waits_for_pending_work() {
        let gpu = open();
        let mut work = work(&gpu);
        let (raw, fence) = (gpu.device.raw.clone(), work.first.fence);
        inject(&gpu, &[vk::Result::TIMEOUT]);
        work.first.submit().unwrap();
        drop(work);
        assert!(all_waited(&gpu));
        assert!(gpu.device.leaks());
        drop(gpu);
        finish(&raw, fence);
    }
}
