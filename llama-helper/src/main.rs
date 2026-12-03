use std::io::{self, BufRead, Write};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use encoding_rs;
use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::LlamaModel;
use llama_cpp_2::token::logit_bias::LlamaLogitBias;
use llama_cpp_2::token::LlamaToken;
use serde::{Deserialize, Serialize};

// ============================================================================
// Protocol Messages (JSON over stdin/stdout)
// ============================================================================

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Request {
    Generate {
        prompt: String,
        max_tokens: Option<i32>,
        context_size: Option<u32>,
        model_path: Option<String>,
        // Sampling parameters
        temperature: Option<f32>,
        top_k: Option<i32>,
        top_p: Option<f32>,
        presence_penalty: Option<f32>,
        frequency_penalty: Option<f32>,
        repeat_penalty: Option<f32>,
        penalty_last_n: Option<i32>,
        stop_tokens: Option<Vec<String>>,
    },
    Ping,
    Shutdown,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Response {
    Response { text: String, error: Option<String> },
    Pong,
    Goodbye,
    Error { message: String },
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct SamplingConfig {
    temperature: f32,
    top_k: i32,
    top_p: f32,
    presence_penalty: f32,
    frequency_penalty: f32,
    repeat_penalty: f32,
    penalty_last_n: i32,
}

impl SamplingConfig {
    fn from_request(
        temperature: Option<f32>,
        top_k: Option<i32>,
        top_p: Option<f32>,
        presence_penalty: Option<f32>,
        frequency_penalty: Option<f32>,
        repeat_penalty: Option<f32>,
        penalty_last_n: Option<i32>,
    ) -> Self {
        let temperature = temperature.unwrap_or(1.0);
        let temperature = if temperature.is_finite() {
            temperature.max(0.0)
        } else {
            0.0
        };
        let top_k = top_k.unwrap_or(64).max(1);
        let top_p = top_p.unwrap_or(0.95);
        let top_p = if top_p.is_finite() && top_p > 0.0 && top_p <= 1.0 {
            top_p
        } else {
            1.0
        };
        let presence_penalty = presence_penalty.unwrap_or(0.0);
        let presence_penalty = if presence_penalty.is_finite() {
            presence_penalty.max(0.0)
        } else {
            0.0
        };
        let frequency_penalty = frequency_penalty.unwrap_or(0.0);
        let frequency_penalty = if frequency_penalty.is_finite() {
            frequency_penalty.max(0.0)
        } else {
            0.0
        };
        let repeat_penalty = repeat_penalty.unwrap_or(1.0);
        let repeat_penalty = if repeat_penalty.is_finite() && repeat_penalty > 0.0 {
            repeat_penalty
        } else {
            1.0
        };
        let penalty_last_n = penalty_last_n.unwrap_or(0).max(0);

        Self {
            temperature,
            top_k,
            top_p,
            presence_penalty,
            frequency_penalty,
            repeat_penalty,
            penalty_last_n,
        }
    }

    fn uses_penalties(&self) -> bool {
        self.penalty_last_n > 0
            && (self.presence_penalty > 0.0
                || self.frequency_penalty > 0.0
                || (self.repeat_penalty - 1.0).abs() > f32::EPSILON)
    }
}

// ============================================================================
// VRAM Detection and GPU Layer Calculation
// ============================================================================

/// Detect available VRAM in GB
fn detect_vram_gb() -> f32 {
    #[cfg(feature = "metal")]
    {
        // macOS Metal: Query recommended max working set size
        if let Some(vram) = detect_metal_vram() {
            eprintln!("Metal VRAM detected: {:.2} GB", vram);
            return vram;
        }
    }

    #[cfg(feature = "cuda")]
    {
        // NVIDIA CUDA: Query device memory
        if let Some(vram) = detect_cuda_vram() {
            eprintln!("CUDA VRAM detected: {:.2} GB", vram);
            return vram;
        }
    }

    #[cfg(feature = "vulkan")]
    {
        // Fork addition (meetily-sv): Vulkan (AMD/Intel) via ggml device query
        if let Some(vram) = detect_vulkan_vram() {
            eprintln!("Vulkan VRAM detected: {:.2} GB free", vram);
            return vram;
        }
    }

    eprintln!("VRAM detection not available, using conservative estimate");
    4.0 // Conservative fallback
}

/// Free memory of the first dedicated GPU as reported by ggml (requires LlamaBackend to be initialised).
/// Integrated GPUs are skipped: they share system RAM, so their "free" figure is not VRAM.
#[cfg(feature = "vulkan")]
fn detect_vulkan_vram() -> Option<f32> {
    llama_cpp_2::list_llama_ggml_backend_devices()
        .into_iter()
        .find(|d| d.device_type == llama_cpp_2::LlamaBackendDeviceType::Gpu)
        .map(|d| d.memory_free as f32 / (1024.0 * 1024.0 * 1024.0))
}

#[cfg(feature = "metal")]
fn detect_metal_vram() -> Option<f32> {
    if let Ok(output) = std::process::Command::new("sysctl")
        .arg("hw.memsize")
        .output()
    {
        if let Ok(stdout) = String::from_utf8(output.stdout) {
            if let Some(bytes_str) = stdout.split(':').nth(1) {
                if let Ok(bytes) = bytes_str.trim().parse::<u64>() {
                    let gb = bytes as f32 / (1024.0 * 1024.0 * 1024.0);
                    // Assume GPU can use ~60% of system memory on Apple Silicon
                    return Some(gb * 0.6);
                }
            }
        }
    }
    None
}

#[cfg(feature = "cuda")]
fn detect_cuda_vram() -> Option<f32> {
    // Use nvidia-smi to query VRAM
    if let Ok(output) = std::process::Command::new("nvidia-smi")
        .args(&["--query-gpu=memory.free", "--format=csv,noheader,nounits"])
        .output()
    {
        if let Ok(stdout) = String::from_utf8(output.stdout) {
            if let Ok(mb) = stdout.trim().parse::<f32>() {
                return Some(mb / 1024.0); // Convert MB to GB
            }
        }
    }
    None
}

/// Calculate safe GPU layer count based on VRAM, model file size, and context size
fn calculate_gpu_layers(
    model_path: &PathBuf,
    model_layers: u32,
    vram_gb: f32,
    context_size: u32,
) -> u32 {
    let file_size_gb = std::fs::metadata(model_path)
        .map(|m| m.len() as f32 / 1024.0 / 1024.0 / 1024.0)
        .unwrap_or(0.0);

    if file_size_gb == 0.0 {
        eprintln!("⚠️ Could not determine model file size, using conservative default");
        return 0;
    }

    // Heuristic: Estimate KV cache size
    // 7B models (approx > 2.5GB) usually have 4096 hidden dim -> ~256MB per 1k context
    // 1B models (approx < 2.5GB) usually have 2048 hidden dim -> ~128MB per 1k context
    let kv_per_1k_gb = if file_size_gb > 2.5 { 0.25 } else { 0.12 };
    let total_kv_gb = (context_size as f32 / 1000.0) * kv_per_1k_gb;

    // Safety buffer (500MB) for OS/Display
    let safe_vram = vram_gb - 0.5;

    // For debugging
    eprintln!("📊 VRAM Analysis:");
    eprintln!("   • Available: {:.2} GB", vram_gb);
    eprintln!("   • Safe Limit: {:.2} GB", safe_vram);
    eprintln!("   • Model Weights: {:.2} GB", file_size_gb);
    eprintln!(
        "   • KV Cache ({} ctx): {:.2} GB",
        context_size, total_kv_gb
    );

    if safe_vram <= 0.0 {
        eprintln!("⚠️ No safe VRAM available, using CPU only");
        return 0;
    }

    // Calculate cost per layer
    let weight_per_layer = file_size_gb / model_layers as f32;
    let kv_per_layer = total_kv_gb / model_layers as f32;
    let total_per_layer = weight_per_layer + kv_per_layer;

    // Calculate how many layers fit
    let safe_layers = (safe_vram / total_per_layer).floor() as u32;
    let layers = safe_layers.min(model_layers);

    eprintln!(
        "   • Cost per layer: {:.2} MB (Weights) + {:.2} MB (KV) = {:.2} MB",
        weight_per_layer * 1024.0,
        kv_per_layer * 1024.0,
        total_per_layer * 1024.0
    );

    if layers < model_layers {
        eprintln!(
            "⚠️ Memory constrained. Offloading {}/{} layers ({:.1}%)",
            layers,
            model_layers,
            (layers as f32 / model_layers as f32) * 100.0
        );
    } else {
        // fork (meetily-sv): model_layers is only a size-based guess (33), but e.g. Gemma 4 12B has 48
        // blocks, so returning it left 16 layers on the CPU. When everything fits, ask for all layers;
        // llama.cpp clamps n_gpu_layers to the model's real count.
        eprintln!("✅ Full offload possible (all layers)");
        return ALL_GPU_LAYERS;
    }

    layers
}

/// fork (meetily-sv): reads the `tokenizer.ggml.suppress_tokens` array straight from a GGUF header.
/// llama.cpp does not expose array metadata through `llama_model_meta_val_str`, so the header is
/// walked here (every other key/value is skipped). Returns an empty list if the key is absent.
fn read_gguf_suppress_tokens<R: std::io::Read>(mut r: R) -> std::io::Result<Vec<i32>> {
    use std::io::{Error, ErrorKind};
    fn u32_(r: &mut impl std::io::Read) -> std::io::Result<u32> {
        let mut b = [0u8; 4];
        r.read_exact(&mut b)?;
        Ok(u32::from_le_bytes(b))
    }
    fn u64_(r: &mut impl std::io::Read) -> std::io::Result<u64> {
        let mut b = [0u8; 8];
        r.read_exact(&mut b)?;
        Ok(u64::from_le_bytes(b))
    }
    fn skip(r: &mut impl std::io::Read, n: u64) -> std::io::Result<()> {
        let mut limited = std::io::Read::take(&mut *r, n);
        let copied = std::io::copy(&mut limited, &mut std::io::sink())?;
        if copied == n { Ok(()) } else { Err(ErrorKind::UnexpectedEof.into()) }
    }
    fn scalar_size(t: u32) -> Option<u64> {
        match t {
            0 | 1 | 7 => Some(1),   // u8, i8, bool
            2 | 3 => Some(2),       // u16, i16
            4 | 5 | 6 => Some(4),   // u32, i32, f32
            10 | 11 | 12 => Some(8), // u64, i64, f64
            _ => None,
        }
    }
    fn skip_value(r: &mut impl std::io::Read, t: u32) -> std::io::Result<()> {
        if let Some(n) = scalar_size(t) {
            return skip(r, n);
        }
        match t {
            8 => {
                let n = u64_(r)?;
                skip(r, n)
            }
            9 => {
                let et = u32_(r)?;
                let n = u64_(r)?;
                match scalar_size(et) {
                    Some(size) => skip(
                        r,
                        size.checked_mul(n).ok_or_else(|| {
                            Error::new(ErrorKind::InvalidData, "GGUF array size overflow")
                        })?,
                    ),
                    None => (0..n).try_for_each(|_| skip_value(r, et)),
                }
            }
            _ => Err(Error::new(ErrorKind::InvalidData, format!("unknown GGUF type {t}"))),
        }
    }

    let mut magic = [0u8; 4];
    r.read_exact(&mut magic)?;
    if &magic != b"GGUF" {
        return Err(Error::new(ErrorKind::InvalidData, "not a GGUF file"));
    }
    let _version = u32_(&mut r)?;
    let _n_tensors = u64_(&mut r)?;
    let n_kv = u64_(&mut r)?;
    // Untrusted file: bound every length before allocating.
    const MAX_KEY_LEN: u64 = 4096;
    const MAX_SUPPRESS_TOKENS: u64 = 4096;
    for _ in 0..n_kv {
        let key_len = u64_(&mut r)?;
        if key_len > MAX_KEY_LEN {
            return Err(Error::new(ErrorKind::InvalidData, "GGUF key too long"));
        }
        let mut key = vec![0u8; key_len as usize];
        r.read_exact(&mut key)?;
        let t = u32_(&mut r)?;
        if key == b"tokenizer.ggml.suppress_tokens" && t == 9 {
            let et = u32_(&mut r)?;
            let n = u64_(&mut r)?;
            if et != 5 && et != 4 {
                return Err(Error::new(ErrorKind::InvalidData, "suppress_tokens is not an int32 array"));
            }
            if n > MAX_SUPPRESS_TOKENS {
                return Err(Error::new(ErrorKind::InvalidData, "suppress_tokens list too long"));
            }
            return (0..n)
                .map(|_| {
                    let v = u32_(&mut r)?;
                    i32::try_from(v).map_err(|_| {
                        Error::new(ErrorKind::InvalidData, "suppress_tokens id out of range")
                    })
                })
                .collect();
        }
        skip_value(&mut r, t)?;
    }
    Ok(Vec::new())
}

/// n_gpu_layers value meaning "every layer"; llama.cpp clamps it to the model's layer count.
const ALL_GPU_LAYERS: u32 = 999;

/// Get default GPU layer count with smart detection
fn get_default_gpu_layers(model_path: &PathBuf, context_size: u32) -> u32 {
    let vram = detect_vram_gb();
    // TODO: Use actual model metadata instead of heuristics
    // Heuristic: Estimate total layers based on file size
    // 7B models (Q4) are ~4.1GB and have ~32-35 layers
    // 1B models (Q4) are ~1.1GB and have ~20-28 layers
    let file_size_gb = std::fs::metadata(model_path)
        .map(|m| m.len() as f32 / 1024.0 / 1024.0 / 1024.0)
        .unwrap_or(0.0);

    let estimated_layers = if file_size_gb > 2.5 { 33 } else { 28 };

    calculate_gpu_layers(model_path, estimated_layers, vram, context_size)
}

// ============================================================================
// Model State Management
// ============================================================================

struct ModelState {
    backend: LlamaBackend,
    model: Option<LlamaModel>,
    model_path: Option<PathBuf>,
    context_size: u32,
    last_activity: Arc<AtomicU64>,
}

impl ModelState {
    fn new() -> Result<Self> {
        let backend = LlamaBackend::init().context("Failed to init LlamaBackend")?;
        Ok(Self {
            backend,
            model: None,
            model_path: None,
            context_size: 2048,
            last_activity: Arc::new(AtomicU64::new(Self::current_timestamp())),
        })
    }

    fn current_timestamp() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
    }

    fn update_activity(&self) {
        self.last_activity
            .store(Self::current_timestamp(), Ordering::SeqCst);
    }

    fn seconds_since_activity(&self) -> u64 {
        Self::current_timestamp() - self.last_activity.load(Ordering::SeqCst)
    }

    fn load_model_if_needed(&mut self, model_path: PathBuf, context_size: u32) -> Result<()> {
        // Check if model is already loaded
        if let Some(ref loaded_path) = self.model_path {
            if loaded_path == &model_path && self.context_size == context_size {
                eprintln!("✓ Model already loaded");
                self.update_activity();
                return Ok(());
            }
        }

        eprintln!("📥 Loading model: {}", model_path.display());

        // Detect GPU layers
        let gpu_layers = get_default_gpu_layers(&model_path, context_size);

        // Configure model parameters with GPU offload
        let model_params = LlamaModelParams::default().with_n_gpu_layers(gpu_layers);
        let model_params = pin!(model_params);

        let model = LlamaModel::load_from_file(&self.backend, model_path.clone(), &model_params)
            .with_context(|| format!("unable to load model at {:?}", model_path))?;

        self.model = Some(model);
        self.model_path = Some(model_path);
        self.context_size = context_size;
        self.update_activity();

        eprintln!("✅ Model loaded successfully");
        Ok(())
    }

    fn generate(
        &mut self,
        prompt: String,
        max_tokens: i32,
        sampling: SamplingConfig,
        stop_tokens: Vec<String>,
    ) -> Result<String> {
        let start_time = Instant::now();
        let model = self.model.as_ref().context("Model not loaded")?;

        // Calculate thread count (conservative default: max(1, (Cores / 2) + 2))
        // This ensures the UI thread is never starved
        let threads: i32 = std::thread::available_parallelism()
            .map(|n| {
                let cores = n.get() as i32;
                ((cores / 2) + 2).max(1)
            })
            .unwrap_or(2);

        let ctx_params = LlamaContextParams::default()
            .with_n_ctx(Some(
                NonZeroU32::new(self.context_size).context("Invalid ctx size")?,
            ))
            .with_n_batch(self.context_size)
            .with_n_threads(threads)
            .with_n_threads_batch(threads);

        let mut ctx = model
            .new_context(&self.backend, ctx_params)
            .context("unable to create the llama_context")?;

        // llama-cpp-2 >= 0.1.158: tokenisation lives on the vocab. add_special = add BOS when the
        // model wants one (was AddBos::Always), parse_special = true so chat-template markers work.
        let vocab = model.vocab();
        let tokens_list = vocab.tokenize(prompt.as_bytes(), true, true);
        if tokens_list.is_empty() {
            anyhow::bail!("failed to tokenize prompt (no tokens)");
        }

        eprintln!("📝 Tokenized prompt: {} tokens", tokens_list.len());

        // Use context size for batch capacity to handle long prompts
        let batch_size = self.context_size as usize;
        let mut batch = LlamaBatch::new(batch_size, 1);

        let last_index: i32 = (tokens_list.len() - 1) as i32;
        for (i, token) in (0_i32..).zip(tokens_list.into_iter()) {
            let is_last = i == last_index;
            batch
                .add(token, i, &[0], is_last)
                .context("Failed to add token to batch")?;
        }

        ctx.decode(&mut batch).context("llama_decode() failed")?;
        let prompt_time = start_time.elapsed();

        let n_prompt_tokens = batch.n_tokens();
        let mut n_cur = n_prompt_tokens;
        let mut decoder = encoding_rs::UTF_8.new_decoder();
        let mut output = String::new();

        eprintln!("🔄 Starting generation (max_tokens: {})", max_tokens);

        use llama_cpp_2::sampling::LlamaSampler;

        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u32;
        // fork (meetily-sv): honour the GGUF's tokenizer.ggml.suppress_tokens. Gemma 4 lists its
        // <audio|>/<image|> markers there; without this they were sampled mid-word in summaries.
        let mut chain: Vec<LlamaSampler> = Vec::new();
        let suppressed = self
            .model_path
            .as_ref()
            .map(|path| {
                std::fs::File::open(path)
                    .and_then(|f| read_gguf_suppress_tokens(std::io::BufReader::new(f)))
                    .unwrap_or_else(|e| {
                        eprintln!("⚠️ Could not read suppress_tokens from GGUF: {e}");
                        Vec::new()
                    })
            })
            .unwrap_or_default();
        // Only ids inside the vocabulary may reach llama.cpp's logit-bias sampler.
        let n_vocab = vocab.n_tokens();
        let suppressed: Vec<i32> = suppressed
            .into_iter()
            .filter(|&id| {
                let ok = id >= 0 && id < n_vocab;
                if !ok {
                    eprintln!("⚠️ Ignoring suppress_tokens id {id} outside vocab (n_vocab={n_vocab})");
                }
                ok
            })
            .collect();
        if !suppressed.is_empty() {
            eprintln!("🚫 Suppressing tokens from GGUF metadata: {:?}", suppressed);
            let biases: Vec<LlamaLogitBias> = suppressed
                .iter()
                .map(|&id| LlamaLogitBias::new(LlamaToken::new(id), f32::NEG_INFINITY))
                .collect();
            chain.push(LlamaSampler::logit_bias(vocab.n_tokens(), &biases));
        }
        if sampling.uses_penalties() {
            chain.push(LlamaSampler::penalties(
                vocab.n_tokens(),
                sampling.penalty_last_n,
                sampling.repeat_penalty,
                sampling.frequency_penalty,
                sampling.presence_penalty,
            ));
        }
        if sampling.temperature <= 0.0 {
            chain.push(LlamaSampler::greedy());
        } else {
            chain.push(LlamaSampler::top_k(sampling.top_k));
            chain.push(LlamaSampler::top_p(sampling.top_p, 1));
            chain.push(LlamaSampler::temp(sampling.temperature));
            chain.push(LlamaSampler::dist(seed));
        }
        let sampler = LlamaSampler::chain_simple(chain);
        let mut sampler = pin!(sampler);

        loop {
            // Check if we've generated enough tokens
            if (n_cur - n_prompt_tokens) >= max_tokens {
                eprintln!("✓ Reached max_tokens limit");
                break;
            }

            let token = sampler.as_mut().sample(&ctx, batch.n_tokens() - 1);
            sampler.as_mut().accept(token);

            if vocab.is_eog(token) {
                eprintln!(
                    "✓ End-of-generation token reached (generated {} chars)",
                    output.len()
                );
                break;
            }

            // llama-cpp-2 >= 0.1.158 sizes the buffer itself (no InsufficientBufferSpace retry needed).
            let output_bytes = vocab.token_to_piece(token, true, None);

            let mut token_text = String::with_capacity(32);
            let _ = decoder.decode_to_string(&output_bytes, &mut token_text, false);
            output.push_str(&token_text);

            // Check for model-specific stop tokens
            let mut should_stop = false;
            for stop_token in &stop_tokens {
                if output.contains(stop_token) {
                    eprintln!(
                        "✓ Stop token '{}' detected (generated {} chars)",
                        stop_token,
                        output.len()
                    );
                    // Remove the stop token from output
                    output = output.replace(stop_token, "").trim_end().to_string();
                    should_stop = true;
                    break;
                }
            }
            if should_stop {
                break;
            }

            batch.clear();
            batch
                .add(token, n_cur, &[0], true)
                .context("Failed to add generated token to batch")?;
            n_cur += 1;
            ctx.decode(&mut batch).context("failed to eval")?;
        }

        // Generation statistics
        let total_time = start_time.elapsed();
        let gen_time = total_time.saturating_sub(prompt_time);
        let output_tokens = (n_cur - n_prompt_tokens) as u64;
        let prompt_tokens = n_prompt_tokens as u64;

        let tokens_per_sec = if gen_time.as_secs_f64() > 0.0 {
            output_tokens as f64 / gen_time.as_secs_f64()
        } else {
            0.0
        };

        eprintln!("📊 Generation Statistics:");
        eprintln!("   • Prompt tokens: {}", prompt_tokens);
        eprintln!("   • Output tokens: {}", output_tokens);
        eprintln!("   • Prompt processing: {:.2}s", prompt_time.as_secs_f64());
        eprintln!("   • Generation time: {:.2}s", gen_time.as_secs_f64());
        eprintln!("   • Total time: {:.2}s", total_time.as_secs_f64());
        eprintln!("   • Speed: {:.2} tokens/sec", tokens_per_sec);

        self.update_activity();
        Ok(output)
    }
}

// ============================================================================
// Main Loop with Keep-Alive Protocol
// ============================================================================

fn send_response(response: &Response) -> Result<()> {
    let json = serde_json::to_string(response)?;
    println!("{}", json);
    io::stdout().flush()?;
    Ok(())
}

fn main() -> Result<()> {
    // Get idle timeout from environment variable (default 5 minutes)
    let idle_timeout_secs = std::env::var("LLAMA_IDLE_TIMEOUT")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(300); // 5 minutes default

    eprintln!(
        "🦙 llama-helper starting (idle timeout: {}s)",
        idle_timeout_secs
    );

    let mut state = ModelState::new()?;

    let stdin = io::stdin();
    let mut stdin_lock = stdin.lock();
    let mut buffer = String::new();

    loop {
        // Check idle timeout
        if state.seconds_since_activity() > idle_timeout_secs {
            eprintln!("💤 Idle timeout reached, shutting down");
            send_response(&Response::Goodbye)?;
            break;
        }

        // Read line from stdin
        buffer.clear();
        match stdin_lock.read_line(&mut buffer) {
            Ok(0) => {
                // EOF reached
                eprintln!("📪 EOF received, shutting down");
                break;
            }
            Ok(_) => {
                let line = buffer.trim();
                if line.is_empty() {
                    continue;
                }

                // Parse request
                match serde_json::from_str::<Request>(line) {
                    Ok(Request::Generate {
                        prompt,
                        max_tokens,
                        context_size,
                        model_path,
                        temperature,
                        top_k,
                        top_p,
                        presence_penalty,
                        frequency_penalty,
                        repeat_penalty,
                        penalty_last_n,
                        stop_tokens,
                    }) => {
                        let max_tokens = max_tokens.unwrap_or(512);
                        let context_size = context_size.unwrap_or(2048);

                        let sampling = SamplingConfig::from_request(
                            temperature,
                            top_k,
                            top_p,
                            presence_penalty,
                            frequency_penalty,
                            repeat_penalty,
                            penalty_last_n,
                        );
                        let stop_tokens = stop_tokens.unwrap_or_else(Vec::new);

                        // Load model if path provided
                        if let Some(path_str) = model_path {
                            let path = PathBuf::from(path_str);
                            if let Err(e) = state.load_model_if_needed(path, context_size) {
                                send_response(&Response::Response {
                                    text: String::new(),
                                    error: Some(format!("Failed to load model: {}", e)),
                                })?;
                                continue;
                            }
                        }

                        // Generate response with sampling parameters
                        match state.generate(
                            prompt,
                            max_tokens,
                            sampling,
                            stop_tokens,
                        ) {
                            Ok(text) => {
                                send_response(&Response::Response { text, error: None })?;
                            }
                            Err(e) => {
                                send_response(&Response::Response {
                                    text: String::new(),
                                    error: Some(format!("Generation failed: {}", e)),
                                })?;
                            }
                        }
                    }
                    Ok(Request::Ping) => {
                        state.update_activity();
                        send_response(&Response::Pong)?;
                    }
                    Ok(Request::Shutdown) => {
                        eprintln!("🛑 Shutdown requested");
                        send_response(&Response::Goodbye)?;
                        break;
                    }
                    Err(e) => {
                        eprintln!("❌ Failed to parse request: {}", e);
                        send_response(&Response::Error {
                            message: format!("Invalid request: {}", e),
                        })?;
                    }
                }
            }
            Err(e) => {
                eprintln!("❌ Error reading stdin: {}", e);
                break;
            }
        }
    }

    eprintln!("👋 llama-helper exiting");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gguf_with(kvs: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut b = b"GGUF".to_vec();
        b.extend(3u32.to_le_bytes());
        b.extend(0u64.to_le_bytes());
        b.extend((kvs.len() as u64).to_le_bytes());
        for (key, typed_value) in kvs {
            b.extend((key.len() as u64).to_le_bytes());
            b.extend(key.as_bytes());
            b.extend(typed_value);
        }
        b
    }

    fn string_value(s: &str) -> Vec<u8> {
        let mut v = 8u32.to_le_bytes().to_vec();
        v.extend((s.len() as u64).to_le_bytes());
        v.extend(s.as_bytes());
        v
    }

    fn i32_array(items: &[i32]) -> Vec<u8> {
        let mut v = 9u32.to_le_bytes().to_vec();
        v.extend(5u32.to_le_bytes());
        v.extend((items.len() as u64).to_le_bytes());
        items.iter().for_each(|i| v.extend(i.to_le_bytes()));
        v
    }

    #[test]
    fn reads_suppress_tokens_after_skipping_other_keys() {
        let mut string_array = 9u32.to_le_bytes().to_vec();
        string_array.extend(8u32.to_le_bytes());
        string_array.extend(2u64.to_le_bytes());
        for s in ["<pad>", "<audio|>"] {
            string_array.extend((s.len() as u64).to_le_bytes());
            string_array.extend(s.as_bytes());
        }
        let mut u32_value = 4u32.to_le_bytes().to_vec();
        u32_value.extend(48u32.to_le_bytes());
        let file = gguf_with(&[
            ("general.architecture", string_value("gemma4")),
            ("gemma4.block_count", u32_value),
            ("tokenizer.ggml.tokens", string_array),
            ("tokenizer.ggml.suppress_tokens", i32_array(&[258883, 258882])),
        ]);
        assert_eq!(read_gguf_suppress_tokens(&file[..]).unwrap(), vec![258883, 258882]);
    }

    #[test]
    fn rejects_hostile_gguf_headers() {
        // Oversized key length must fail before allocating.
        let mut huge_key = b"GGUF".to_vec();
        huge_key.extend(3u32.to_le_bytes());
        huge_key.extend(0u64.to_le_bytes());
        huge_key.extend(1u64.to_le_bytes());
        huge_key.extend(u64::MAX.to_le_bytes());
        assert!(read_gguf_suppress_tokens(&huge_key[..]).is_err());

        // Token id that does not fit in i32 is rejected.
        let mut bad_id = 9u32.to_le_bytes().to_vec();
        bad_id.extend(4u32.to_le_bytes());
        bad_id.extend(1u64.to_le_bytes());
        bad_id.extend(u32::MAX.to_le_bytes());
        let file = gguf_with(&[("tokenizer.ggml.suppress_tokens", bad_id)]);
        assert!(read_gguf_suppress_tokens(&file[..]).is_err());

        // Array whose byte size overflows u64 is rejected, not wrapped.
        let mut overflow = 9u32.to_le_bytes().to_vec();
        overflow.extend(10u32.to_le_bytes());
        overflow.extend(u64::MAX.to_le_bytes());
        let file = gguf_with(&[("some.array", overflow)]);
        assert!(read_gguf_suppress_tokens(&file[..]).is_err());
    }

    #[test]
    fn missing_suppress_tokens_gives_empty_list() {
        let file = gguf_with(&[("general.architecture", string_value("qwen35"))]);
        assert!(read_gguf_suppress_tokens(&file[..]).unwrap().is_empty());
        assert!(read_gguf_suppress_tokens(&b"NOPE"[..]).is_err());
    }

    #[test]
    fn generate_request_defaults_penalties_when_omitted() {
        let json = r#"{"type":"generate","prompt":"summarize","temperature":0.5,"top_k":20,"top_p":0.8}"#;
        let request: Request = serde_json::from_str(json).unwrap();
        let Request::Generate {
            temperature,
            top_k,
            top_p,
            presence_penalty,
            frequency_penalty,
            repeat_penalty,
            penalty_last_n,
            ..
        } = request else {
            panic!("expected generate request");
        };

        let sampling = SamplingConfig::from_request(
            temperature,
            top_k,
            top_p,
            presence_penalty,
            frequency_penalty,
            repeat_penalty,
            penalty_last_n,
        );

        assert_eq!(sampling.presence_penalty, 0.0);
        assert_eq!(sampling.frequency_penalty, 0.0);
        assert_eq!(sampling.repeat_penalty, 1.0);
        assert_eq!(sampling.penalty_last_n, 0);
        assert!(!sampling.uses_penalties());
    }

    #[test]
    fn generate_request_deserializes_qwen_penalties() {
        let json = r#"{"type":"generate","prompt":"summarize","temperature":0.5,"top_k":20,"top_p":0.8,"presence_penalty":0.3,"frequency_penalty":0.0,"repeat_penalty":1.05,"penalty_last_n":256}"#;
        let request: Request = serde_json::from_str(json).unwrap();
        let Request::Generate {
            temperature,
            top_k,
            top_p,
            presence_penalty,
            frequency_penalty,
            repeat_penalty,
            penalty_last_n,
            ..
        } = request else {
            panic!("expected generate request");
        };

        let sampling = SamplingConfig::from_request(
            temperature,
            top_k,
            top_p,
            presence_penalty,
            frequency_penalty,
            repeat_penalty,
            penalty_last_n,
        );

        assert_eq!(sampling.temperature, 0.5);
        assert_eq!(sampling.top_k, 20);
        assert_eq!(sampling.top_p, 0.8);
        assert_eq!(sampling.presence_penalty, 0.3);
        assert_eq!(sampling.frequency_penalty, 0.0);
        assert_eq!(sampling.repeat_penalty, 1.05);
        assert_eq!(sampling.penalty_last_n, 256);
        assert!(sampling.uses_penalties());
    }
}
