//! Runs the module of a plugin with strict limits.

use std::collections::BTreeMap;
use std::sync::Arc;

use parking_lot::Mutex;
use recadra_audio::{Processor, SAMPLE_RATE};
use recadra_core::{Error, Result};
use recadra_scenes::FilterKind;
use wasmi::{
    Caller, Config, Engine, Extern, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder,
    TrapCode, TypedFunc,
};

use crate::manifest::{API_VERSION, PluginManifest, PluginPermission};

/// Samples per channel in one call, 10 ms.
const MAX_FRAMES: usize = recadra_audio::BLOCK;

const MAX_MEMORY: usize = 16 << 20;

/// Instructions for one block of 10 ms. The interpreter needs up to about 2 ms for them,
/// so a plugin can never hold up the sound.
const BLOCK_FUEL: u64 = 1_000_000;

/// Instructions for starting, which happens on the audio thread as well.
const START_FUEL: u64 = 20_000_000;

/// Log messages per instance. More would only fill the log.
const MAX_MESSAGES: u32 = 50;

const MAX_MESSAGE_BYTES: usize = 200;

pub(crate) fn engine() -> Engine {
    let mut config = Config::default();
    config
        .consume_fuel(true)
        .wasm_memory64(false)
        .wasm_multi_memory(false);
    Engine::new(&config)
}

struct Data {
    limits: StoreLimits,
    plugin: String,
    messages: u32,
}

/// Why a plugin does not work, by plugin id.
pub(crate) type Problems = Arc<Mutex<BTreeMap<String, String>>>;

/// A running instance for one filter of one source.
pub(crate) struct Instance {
    store: Store<Data>,
    memory: Memory,
    process: TypedFunc<i32, ()>,
    set_param: TypedFunc<(i32, f32), ()>,
    /// Address of the samples of each channel.
    buffers: Vec<usize>,
    latency: usize,
}

fn describe(error: &wasmi::Error) -> String {
    match error.as_trap_code() {
        Some(TrapCode::OutOfFuel) => "It needed too much computing time.".into(),
        Some(TrapCode::MemoryOutOfBounds) => "It accessed memory that does not exist.".into(),
        Some(TrapCode::UnreachableCodeReached) => "It stopped with an internal error.".into(),
        Some(code) => format!("It stopped with an error ({code})."),
        None => {
            let text = error.to_string();
            format!(
                "{}.",
                text.trim_end_matches('.')
                    .chars()
                    .take(300)
                    .collect::<String>()
            )
        }
    }
}

fn failed(error: wasmi::Error) -> Error {
    Error::new(
        recadra_core::ErrorKind::Backend,
        "The plugin does not work.",
    )
    .with_detail(describe(&error))
}

fn wrong(what: &str) -> Error {
    Error::new(
        recadra_core::ErrorKind::Backend,
        format!("The plugin does not work. {what}"),
    )
}

fn log(mut caller: Caller<'_, Data>, pointer: i32, len: i32) {
    if caller.data().messages >= MAX_MESSAGES {
        return;
    }
    caller.data_mut().messages += 1;
    let Some(Extern::Memory(memory)) = caller.get_export("memory") else {
        return;
    };
    let mut bytes = vec![0; (len.max(0) as usize).min(MAX_MESSAGE_BYTES)];
    if memory
        .read(&caller, pointer as u32 as usize, &mut bytes)
        .is_ok()
    {
        let text = String::from_utf8_lossy(&bytes);
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        tracing::info!(target: "plugin", plugin = caller.data().plugin, "{text}");
    }
}

impl Instance {
    pub fn new(module: &Module, manifest: &PluginManifest, channels: usize) -> Result<Self> {
        let limits = StoreLimitsBuilder::new()
            .memory_size(MAX_MEMORY)
            .table_elements(10_000)
            .instances(1)
            .memories(1)
            .tables(4)
            .build();
        let data = Data {
            limits,
            plugin: manifest.id.clone(),
            messages: 0,
        };
        let mut store = Store::new(module.engine(), data);
        store.limiter(|data| &mut data.limits);
        store.set_fuel(START_FUEL).map_err(failed)?;

        let mut linker = Linker::new(module.engine());
        if manifest.permissions.contains(&PluginPermission::Log) {
            linker
                .func_wrap("recadra", "log", log)
                .map_err(|e| wrong(&e.to_string()))?;
        }
        for import in module.imports() {
            let known = (import.module(), import.name()) == ("recadra", "log");
            if known && !manifest.permissions.contains(&PluginPermission::Log) {
                return Err(wrong(
                    "It writes to the log without asking for that permission.",
                ));
            }
            if !known {
                return Err(wrong(&format!(
                    "It needs the function {}.{}, which plugins cannot use.",
                    import.module(),
                    import.name()
                )));
            }
        }
        let instance = linker
            .instantiate_and_start(&mut store, module)
            .map_err(failed)?;
        let missing = |name: &str| wrong(&format!("It does not provide {name}."));
        let memory = instance
            .get_memory(&store, "memory")
            .ok_or_else(|| missing("its memory"))?;

        macro_rules! function {
            ($name:literal) => {
                instance
                    .get_typed_func(&store, $name)
                    .map_err(|_| missing($name))?
            };
        }
        let version: TypedFunc<(), i32> = function!("recadra_api_version");
        let init: TypedFunc<(f32, i32, i32), i32> = function!("recadra_init");
        let buffer: TypedFunc<i32, i32> = function!("recadra_buffer");
        let set_param = function!("recadra_set_param");
        let process = function!("recadra_process");
        let latency = instance
            .get_typed_func::<(), i32>(&store, "recadra_latency")
            .ok();

        let api = version.call(&mut store, ()).map_err(failed)?;
        if api != API_VERSION as i32 {
            return Err(wrong(&format!(
                "Its module was built for interface version {api}."
            )));
        }
        let arguments = (SAMPLE_RATE as f32, channels as i32, MAX_FRAMES as i32);
        if init.call(&mut store, arguments).map_err(failed)? != 0 {
            return Err(wrong(&format!("It cannot work with {channels} channels.")));
        }
        let mut buffers = Vec::new();
        for channel in 0..channels {
            let address = buffer.call(&mut store, channel as i32).map_err(failed)? as u32 as usize;
            let end = address.checked_add(MAX_FRAMES * 4);
            if !address.is_multiple_of(4) || end.is_none_or(|end| end > memory.data_size(&store)) {
                return Err(wrong("Its buffers are outside of its memory."));
            }
            buffers.push(address);
        }
        let latency = match latency {
            Some(function) => function.call(&mut store, ()).map_err(failed)?,
            None => 0,
        };
        let latency = latency.clamp(0, SAMPLE_RATE as i32) as usize;
        Ok(Self {
            store,
            memory,
            process,
            set_param,
            buffers,
            latency,
        })
    }

    pub fn set_params(
        &mut self,
        manifest: &PluginManifest,
        values: &BTreeMap<String, f32>,
    ) -> Result<()> {
        self.store.set_fuel(BLOCK_FUEL).map_err(failed)?;
        for (n, param) in manifest.params.iter().enumerate() {
            let value = values.get(&param.id).copied().unwrap_or(param.default);
            let value = value.clamp(param.min, param.max);
            self.set_param
                .call(&mut self.store, (n as i32, value))
                .map_err(failed)?;
        }
        Ok(())
    }

    /// Changes `audio` only if everything succeeds.
    pub fn process(&mut self, audio: &mut [Vec<f32>]) -> Result<()> {
        let frames = audio.first().map_or(0, Vec::len);
        if frames > MAX_FRAMES || audio.len() != self.buffers.len() {
            return Err(Error::internal("The sound has an unexpected format."));
        }
        let outside = |_| wrong("Its buffers are outside of its memory.");
        for (plane, address) in audio.iter().zip(&self.buffers) {
            self.memory
                .write(&mut self.store, *address, bytemuck::cast_slice(plane))
                .map_err(outside)?;
        }
        self.store.set_fuel(BLOCK_FUEL).map_err(failed)?;
        self.process
            .call(&mut self.store, frames as i32)
            .map_err(failed)?;
        let data = self.memory.data(&self.store);
        let result = |address: usize| data.get(address..address + frames * 4);
        for address in &self.buffers {
            let bytes = result(*address).ok_or_else(|| wrong("Its memory has shrunk."))?;
            let samples = bytes
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
            if samples.clone().any(|v| !v.is_finite()) {
                return Err(wrong("It produced invalid sound."));
            }
        }
        for (plane, address) in audio.iter_mut().zip(&self.buffers) {
            if let Some(bytes) = result(*address) {
                for (out, b) in plane.iter_mut().zip(bytes.chunks_exact(4)) {
                    *out = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                }
            }
        }
        Ok(())
    }
}

/// Puts an instance into the filter chain of a source.
pub(crate) struct PluginStage {
    pub manifest: Arc<PluginManifest>,
    /// Gone after a failure. The sound then passes through unchanged.
    pub instance: Option<Instance>,
    pub problems: Problems,
}

impl PluginStage {
    fn switch_off(&mut self, error: &Error) {
        self.instance = None;
        let reason = match &error.detail {
            Some(detail) => format!("{} {detail}", error.message),
            None => error.message.clone(),
        };
        tracing::error!(plugin = self.manifest.id, reason, "plugin switched off");
        self.problems
            .lock()
            .insert(self.manifest.id.clone(), reason);
    }
}

impl Processor for PluginStage {
    fn process(&mut self, audio: &mut [Vec<f32>]) {
        if let Some(instance) = &mut self.instance
            && let Err(e) = instance.process(audio)
        {
            self.switch_off(&e);
        }
    }

    fn configure(&mut self, kind: &FilterKind) -> bool {
        let FilterKind::Plugin(filter) = kind else {
            return false;
        };
        // After a failure, changed settings start the plugin again.
        let Some(instance) = &mut self.instance else {
            return false;
        };
        if filter.plugin_id != self.manifest.id {
            return false;
        }
        if let Err(e) = instance.set_params(&self.manifest, &filter.params) {
            self.switch_off(&e);
        }
        true
    }

    fn latency(&self) -> usize {
        self.instance.as_ref().map_or(0, |i| i.latency)
    }
}
