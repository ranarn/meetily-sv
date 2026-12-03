# Which open-weight LLMs that fit in 16 GB VRAM (GGUF, llama.cpp Vulkan via llama-cpp-2 0.1.161) produce better Swedish meeting summaries than Qwen3.5-9B Q4_K_M and Gemma 4 12B QAT Q4?

**Date:** 2026-12-03
**Status:** Partially answered

No public benchmark measures Swedish *meeting* summarization. The best primary evidence is the EuroEval Swedish generative leaderboard. It scores Swedish NLU plus news summarization (SweDN), at full precision, with an 8k context. On that evidence no model of 14B or fewer parameters sits in a clearly better rank tier than Gemma 4 12B. A few models tie it or beat it on the summarization dataset alone, and a few larger models rank higher but only fit 16 GB at about 3-4 bits.

## Question

As of December 2026, which open-weight LLMs meet all of these conditions?

- They fit in 16 GB VRAM (AMD RX 9070 XT, Vulkan only).
- They run as GGUF in llama.cpp through `llama-cpp-2` / `llama-cpp-sys-2` 0.1.161.
- They produce better Swedish meeting summaries than the two models the app uses now: `Qwen3.5-9B-Q4_K_M.gguf` (unsloth) and `gemma-4-12B-it-qat-UD-Q4_K_XL.gguf` (unsloth).

What is the evidence? This covers three sub-questions:

1. Candidates and their Swedish evidence.
2. A ranking against the current models.
3. Techniques for long-transcript summarization with small models.

Context from this repo, read from the source:

- Models are defined in `frontend/src-tauri/src/summary/summary_engine/models.rs`, with `context_size: 32768`. Only three prompt templates exist: `gemma3`, `gemma4` and `qwen3.5_nonthinking`. Any model that needs another chat format (ChatML, Mistral `[INST]`, Llama 3, gpt-oss harmony) would need a new template entry.
- `llama-helper/Cargo.toml` pins `llama-cpp-2 = "=0.1.161"`. `llama-helper/src/main.rs` sets only `n_ctx`, `n_batch` and threads, so the KV cache uses llama.cpp's default type (f16) and the default flash-attention policy.
- Upstream's summary pipeline (`summary/processor.rs`) has two passes. First it writes an **English** summary ("Write the summary/report in English regardless of transcript language"). Then, if a summary language is set, it translates that summary. For the built-in AI provider it chunks only when the estimated token count is at least `context_size - 300` (`service.rs` l.465). Chunks are `token_threshold - 300` tokens with 100 tokens of overlap, followed by a combine step.

## Findings

### 0. What runtime the app actually has (llama-cpp-sys-2 0.1.161)

- Tag `0.1.161` of `utilityai/llama-cpp-rs` was published on crates.io on 2026-11-03. It pins the `llama.cpp` submodule at commit `d81235049384534c167caea52b85a694f6103d14`. That commit is llama.cpp tag **`b11429` / `v0.6.0`**, dated 2026-10-05. It is 1,520 commits behind llama.cpp master on 2026-12-03, where the latest release is `b12931`.
- `src/llama-arch.cpp` at that commit registers 155 architectures. They include `llama`, `qwen35`, `qwen35moe`, `gemma4`, `mistral3`, `mistral4`, `gpt-oss`, `nemotron_h_moe`, `apertus`, `granitehybrid`, `graniteswitch`, `olmo2`, `exaone4` and `lfm2moe`.
- The `general.architecture` of each candidate GGUF was read from its header via an HTTP range request. Every candidate in the table below uses an architecture that this commit registers. Registered only means the architecture name is known. Nothing was run on Vulkan.
- KV-cache quantization is available through the bindings. `LlamaContextParams::with_type_k`, `with_type_v` (`KvCacheType`) and `with_flash_attention_policy` all exist in `llama-cpp-2` 0.1.161. In llama.cpp at this commit, a quantized **V** cache requires Flash Attention. With the `AUTO` policy llama.cpp turns FA on itself; with FA disabled it fails with "quantized V cache requires flash_attn to be enabled".

### 1. Candidates with Swedish evidence

**Primary Swedish evidence: the EuroEval Swedish generative leaderboard.** The data was read on 2026-12-03 from the CSV bundled in euroeval.com (`swedish_generative` chunk). 506 rows; the newest release date in it is 2026-11-17.

How to read it:

- Rank score is the mean rank across the datasets, and **lower is better**.
- `Rank` is a dense tier, computed with paired bootstrap against the tier anchor.
- Evaluation is **few-shot** unless the row is marked zero-shot.
- `(val)` means the model was evaluated only on the validation splits (256 samples) instead of the test splits.
- Inputs are truncated at 8,192 tokens.
- The summarization dataset is **SweDN**: Dagens Nyheter news articles, where the target is the article's lead paragraph. Its metrics are chrF3++ / chrF4++. A summary in the wrong language scores 0 for that sentence.
- The leaderboard evaluates the original HF weights (BF16/FP8), **not** GGUF quants.
- Swedish has no "chat" (zero-shot instruct) leaderboard; the bundle contains only generative, understanding and all-models.

**Columns in the table below:**

- **Rank / score:** EuroEval Swedish generative rank and rank score.
- **SweDN:** chrF3++ / chrF4++.
- **GGUF:** the exact HF file and its size, taken from the HF API.
- **Fit at 16k:** my estimate, not a measurement: weights plus f16 KV cache at 16,384 tokens, computed from the GGUF header (layers × KV heads × head dim). It excludes llama.cpp compute buffers. The budget is the "15.06 GB free" that `CLAUDE.local.md` records from the app log.
- **Arch:** whether the GGUF's `general.architecture` is registered at llama.cpp `b11429`.

| Model | Params | Rank / score (lower = better) | SweDN chrF3++ / chrF4++ | Released | Licence | GGUF repo / file / size | Fit at 16k? | Arch at b11429 |
|---|---|---|---|---|---|---|---|---|
| **Gemma 4 12B-it** (current) | 12.0B | 8 / 1.86 ± 0.12 (val) | 38.73 / 42.06 | 2026-06-03 | Apache-2.0 | `unsloth/gemma-4-12B-it-qat-GGUF` / `gemma-4-12B-it-qat-UD-Q4_K_XL.gguf` / 6.72 GB | Yes (~7.3 GB; 40 SWA layers with window 1024, 8 global layers with 1 KV head) | `gemma4` ✓ |
| **Qwen3.5-9B** (current) | 9.7B | 11 / 2.05 ± 0.21 (val; listed as a reasoning model) | 38.24 / 40.83 | 2026-02-27 | Apache-2.0 | `unsloth/Qwen3.5-9B-GGUF` / `Qwen3.5-9B-Q4_K_M.gguf` / 5.68 GB | Yes (~6.2 GB; full attention every 4th layer) | `qwen35` ✓ |
| Bielik-11B-v3.2-Instruct (SpeakLeash, Polish-focused) | 11.2B | 8 / 1.85 ± 0.16 (val) | 40.05 / 44.31 | GGUF repo created 2026-11-15 | Apache-2.0 (base repo gated "auto") | `speakleash/Bielik-11B-v3.2-Instruct-GGUF` / `Bielik-11B-v3.2-Instruct.Q4_K_M.gguf` / 6.72 GB (Q5_K_M 7.91, Q6_K 9.16, Q8_0 11.87) | Yes at Q4–Q6 (~10.1 GB at Q4: 50 layers, 8 KV heads × 128) | `llama` ✓ |
| Bielik-11B-v3.0 / v3.1-Instruct | 11.2B | 10 / 2.00 and 1.98 (val) | 40.04 and 38.46 | 2025-12 / 2026-11 | Apache-2.0 | (v3.2 GGUF checked only) | as above | `llama` ✓ |
| Bielik-Minitron-7B-v3.0-Instruct | 7.5B | 14 / 2.21 ± 0.12 (val) | **40.60** / 44.08 | 2026-01-22 | Apache-2.0 | `speakleash/Bielik-Minitron-7B-v3.0-Instruct-GGUF` / `minitron-Bielik-7B-v3.0-Instruct-GGUF.Q4_K_M.gguf` / 4.50 GB (Q8_0 7.95) | Yes (~7.2 GB) | `llama` ✓ |
| Gemma 4 26B-A4B-it (MoE, 4B active) | 25.8B | **7** / 1.82 ± 0.09 (val) | 39.10 / 42.63 | 2026-04-02 | Apache-2.0 | `unsloth/gemma-4-26B-A4B-it-GGUF` / `gemma-4-26B-A4B-it-UD-IQ4_XS.gguf` / 13.60 GB (UD-Q3_K_M 12.73; UD-Q4_K_M 16.95) | Borderline at IQ4_XS (~14.2 GB); no at Q4_K_M | `gemma4` ✓ |
| NbAiLab borealis2-26b-a4b-preview (Norwegian CPT+SFT of Gemma 4 26B-A4B) | 25.8B | 8 / 1.88 ± 0.13 (val) | 40.32 / 42.79 | 2026-08-21 | `nb-license-1.0` (Apache-2.0 plus use restrictions) | `NbAiLab/borealis2-26b-a4b-preview-gguf` / `borealis2-26b-a4b-preview-Q3_K_M.gguf` / 13.29 GB (Q4_K_M 16.80) | Borderline at Q3_K_M; no at Q4_K_M | `gemma4` ✓ |
| Mistral-Small-3.1-24B-Instruct-2503 | 24.0B | **7** / 1.81 ± 0.12 | 37.97 / 40.22 | 2025-03-17 | Apache-2.0 | (3.2 GGUF checked; same architecture) | as 3.2 | `llama` ✓ |
| Mistral-Small-3.2-24B-Instruct-2506 | 24.0B | 8 / 1.84 ± 0.13 | 37.16 / 39.29 | 2025-06-20 | Apache-2.0 | `unsloth/Mistral-Small-3.2-24B-Instruct-2506-GGUF` / `…-IQ4_XS.gguf` / 12.78 GB (Q4_K_M 14.33) | No with f16 KV (~15.5 GB at IQ4_XS); borderline with q8_0 KV (~14.2 GB) | `llama` ✓ |
| gpt-oss-20b (medium reasoning) | 20.9B (MoE) | 11 / 2.07 ± 0.19 | 34.52 / 39.35 | 2025-08-04 | Apache-2.0 | `ggml-org/gpt-oss-20b-GGUF` / `gpt-oss-20b-MXFP4.gguf` / 12.11 GB | Yes (~12.5 GB) | `gpt-oss` ✓ |
| Ministral-3-14B-Instruct-2512 | 13.9B | 14 / 2.24 ± 0.13 (val) | 35.76 / 40.15 | 2025-12-02 | Apache-2.0 | `mistralai/Ministral-3-14B-Instruct-2512-GGUF` / `Ministral-3-14B-Instruct-2512-Q4_K_M.gguf` / 8.24 GB | Yes (~10.9 GB) | `mistral3` ✓ |
| AI-Sweden-Models/Llama-3-8B-instruct | 8.0B | 12 / 2.14 ± 0.05 (val) | 38.90 / 41.47 | 2024-06-01 | Llama 3 licence | `AI-Sweden-Models/Llama-3-8B-instruct-Q4_K_M-gguf` / `llama3-8b-instruct-Q4_K_M.gguf` / 4.92 GB | **No at 16k**: GGUF `context_length` = 8192 | `llama` ✓ |
| EuroLLM-9B-Instruct-2512 | 9.2B | 16 / 2.42 ± 0.05 (val) | 37.82 / 41.65 | 2026-01-26 | Apache-2.0 | `mradermacher/EuroLLM-9B-Instruct-2512-GGUF` / `EuroLLM-9B-Instruct-2512.Q4_K_M.gguf` / 5.58 GB (community) | Yes (~8.4 GB) | `llama` ✓ |
| Apertus-v1.5-8B | 8.9B | 16 / 2.40 ± 0.11 (val) | 38.71 / 42.06 | 2026-07-24 | Apache-2.0 (gated "auto") | `faruk-zahiragic/Apertus-v1.5-8B-GGUF` / `apertus-v1.5-8b-Q4_K_M.gguf` / 5.66 GB (community) | Likely (KV not computed) | `apertus` ✓ |
| Gemma 4 E4B-it | 8.0B | 14 / 2.26 ± 0.18 (val) | 37.64 / 41.06 | 2026-04-02 | Apache-2.0 | not checked | — | `gemma4` ✓ |
| Qwen3.5-35B-A3B | 34.5B (MoE) | 6 / 1.69 ± 0.22 (val) | 38.42 / 40.96 | 2026-02-25 | Apache-2.0 | `unsloth/Qwen3.5-35B-A3B-GGUF` / `…-UD-IQ4_XS.gguf` / 17.49 GB (Q4_K_M 22.02) | **No** (does not fit in VRAM even at IQ4_XS) | `qwen35moe` ✓ |
| NVIDIA Nemotron-3-Nano-30B-A3B | 31.6B (MoE) | 10 / 1.97 ± 0.19 (val) | 33.37 / 39.42 | 2025-12-04 | NVIDIA "other" | `unsloth/Nemotron-3-Nano-30B-A3B-GGUF` / `…-IQ4_XS.gguf` / 18.17 GB | **No** | `nemotron_h_moe` ✓ |

**Models without usable Swedish evidence, or ruled out:**

- **Qwen3.6:** the smallest models are 27B and 35B-A3B (HF `Qwen` org). Qwen3.6-27B ranks 4 (1.59) but is about the same size as Qwen3.8-27B, which is already ruled out.
- **Qwen3.8:** apart from 27B there are only a 2.4T-A95B model and a 180B "Flash-Next".
- **Gemma 4 31B-it** (rank 5, 1.64) and **borealis2-31b-preview** (rank 5, 1.66) are too large.
- **IBM Granite 4.x:** granite-switch-4.1-8b (2026-10) lists 12 languages on its card, and Swedish is not one of them. Its Swedish leaderboard rows are incomplete and unranked.
- **Phi-4 (14B):** only Swedish NLU rows; no SweDN result, unranked.
- **OLMo 3:** Olmo-3-7B-Instruct ranks 24 (3.00); the 32B models are too large.
- **Llama:** Llama-3.1-8B-Instruct ranks 16 (2.44). Meta has released no new small open model since Llama 4 (April 2025, 109B total).
- **GPT-SW3:** 6.7B-v2-instruct scores SweDN 12.51, with a 2,048-token context. Unranked.
- **Viking-13B:** NLU only, with a 4,096-token context. Unranked.
- **AI Sweden:** nothing newer than Llama-3-8B (2024) and two ModernBERT encoders on HF. The national Swedish model announced in February 2026 has no public weights as of this search, according to a news search (secondary sources).
- **Not on the Swedish leaderboard:** EuroLLM1.5-9B-SFT (2026-08) and Llama-Poro-2-8B-Long (Finnish/English).

**Caveats that come straight from the sources:**

- The Bielik rows report every per-dataset uncertainty as `± 0.00`. The other models have real bootstrap margins, so the Bielik numbers carry no visible uncertainty.
- The Bielik card says "56 unique languages … with a particular focus on Polish" and never names Swedish. Its default chat template is a custom ChatML variant with `<think>` handling, read from the GGUF `tokenizer.chat_template`.
- The borealis2 card targets Norwegian and English. It describes itself as "preview quality; outputs may be unstable and may hallucinate", and lists about 2.47B Swedish words in pre-training.
- EuroEval lists Qwen3.5-9B as a reasoning model (🤔). The app runs it with a non-thinking template, so the leaderboard number may not carry over.

### 2. Ranking of the current models against the candidates (Swedish)

All of the following is independent evidence from EuroEval, at full precision. None of it comes from vendor claims.

- **Gemma 4 12B-it beats Qwen3.5-9B overall:** rank tier 8 (1.86 ± 0.12) against tier 11 (2.05 ± 0.21). It also scores slightly higher on SweDN: 38.73 against 38.24 chrF3++.
- **No model of 14B or fewer parameters ranks in a better tier than Gemma 4 12B.** Bielik-11B-v3.2 shares tier 8 (1.85 against 1.86). Every other ≤14B model ranks lower, including Ministral-3-14B, EuroLLM-9B, Gemma 4 E4B, AI Sweden Llama-3-8B, Qwen3-14B and Gemma 3 12B.
- **Only Swedish summarization (SweDN):** several models score 1–2 chrF points above Gemma 4 12B. They are Bielik-Minitron-7B (40.60), borealis2-26b-a4b (40.32), Bielik-11B-v3.2 (40.05) and v3.0 (40.04), and Gemma 4 26B-A4B (39.10). AI Sweden Llama-3-8B scores 38.90, about level with Gemma 4 12B. SweDN measures how well a model reproduces a newspaper's lead paragraph, not how well it summarizes a meeting.
- **Models in a better overall tier (7) that could squeeze into 16 GB:** Gemma 4 26B-A4B-it (1.82) and Mistral-Small-3.1-24B (1.81). Both need ~3–4-bit quants (IQ4_XS or Q3) to fit, while the leaderboard scores are at BF16. A community KL-divergence test (secondary source, below) calls Gemma 4 26B-A4B "the most quantization-sensitive model tested so far, both for weights and for KV cache".
- **Vendor claims only (no Swedish numbers):**
  - Qwen3.5: "201 languages and dialects"; MMMLU 81.2; WMT24++ 72.6.
  - Gemma 4: "35+ languages, pre-trained on 140+"; MMMLU 83.4.
  - Google says Gemma 4 QAT Q4_0 preserves "similar quality to bfloat16". The card publishes no QAT-versus-BF16 numbers.
  - Neither model card mentions Swedish.

### 3. Techniques for long-transcript summaries with small models

- **Chunked / segment-level vs single-pass:**
  - Ryu et al. (arXiv 2606.08445, June 2026) tested on QMSum with Qwen2.5-7B and Gemma-3-12B. Segment-level summarization with refinement (S3) beat single-pass on G-Eval: Gemma-3-12B 4.74 against 4.43, Qwen2.5-7B 4.56 against 4.37. Single-pass quality fell with input length; for inputs over 10K tokens, single-pass summaries were under 1% of the source length. ROUGE-1 favoured single-pass instead (0.287 against 0.148), which the authors attribute to short reference summaries.
  - BooookScore (ICLR 2024), on books: "Incremental updating yields lower BooookScore but higher level of detail than hierarchical merging."
  - Laskar et al. (EMNLP 2023 Industry) compare truncation with chunk-then-merge for AMI, ICSI and QMSum. Only the abstract was read; the PDF text could not be extracted.
- **Effective context length:**
  - RULER (COLM 2024): every model claimed at least 32K context, but performance fell sharply as length grew, and only about half handled 32K effectively.
  - Lost in the Middle (TACL): performance is highest when the relevant information is at the beginning or end of the input.
  - Neither paper tests Qwen3.5 or Gemma 4. EuroEval itself truncates at 8,192 tokens, so its scores say nothing about behaviour at 16–32k.
- **Swedish vs English prompts:** I found no primary study of Swedish (or Nordic) summarization prompts. The general evidence is mixed:
  - Kmainasi et al. 2024 (Arabic, 11 tasks): "on average, the non-native [English] prompt performs the best, followed by mixed and native prompts."
  - "Is Translation All You Need?" (NAACL 2025): translating into English helps English-centric models, but native-language prompting is better for culture-dependent tasks. That claim comes from the search snippet; I did not fetch the paper.
  - The app currently summarizes in English and then translates. No source found evaluates that pipeline against summarizing directly in Swedish.
- **Weight quantization:**
  - Marchisio et al. (Findings EMNLP 2024): quantization harm is "apparent in human evaluation, which automatic metrics severely underestimate". Japanese lost about 16% in human evaluation against about 1.7% on automatic tasks, and non-Latin scripts were hit hardest. Swedish and GGUF k-quants were not tested.
  - The llama.cpp quantize README at `b11429` gives only size and speed for each quant type (Llama-3.1-8B), not quality.
  - At sizes alone, larger quants fit 16 GB comfortably: Qwen3.5-9B Q8_0 is 9.53 GB, Gemma 4 12B Q8_0 is 12.67 GB, and Bielik-11B-v3.2 Q6_K is 9.16 GB.
  - No source measures Q4 against Q5/Q6/Q8 for Swedish summarization.
- **KV-cache quantization (llama.cpp):**
  - It is supported through `with_type_k` / `with_type_v`. A quantized V cache needs Flash Attention (from the source at `b11429`).
  - The only quality data found is a community blog (oobabooga/localbench, 2026-04-24; secondary). Comparing q8_0 with an f16 reference on BF16 weights, KL divergence was 0.024–0.039 for the Qwen 3.6 models but 0.108 for Gemma 4 31B and 0.377 for Gemma 4 26B-A4B. At q4_0, Gemma 4 26B-A4B reached KL 1.088 with 68% top-1 agreement. Gemma 4 12B and Qwen3.5-9B were not tested.
  - For the two current models, f16 KV at 16k is already small (estimated ~0.5–0.6 GB, because of SWA and hybrid attention). KV quantization matters mainly for full-attention models such as Bielik-11B (~3.4 GB) and Mistral-Small (~2.7 GB).

## Sources

- [EuroEval Swedish leaderboard](https://euroeval.com/leaderboards/swedish): primary data, read from the site's bundled CSV chunk `swedish_generative-CN7BLLeP.js` on 2026-12-03.
- [EuroEval leaderboard README](https://github.com/EuroEval/EuroEval/blob/main/src/frontend/md/leaderboards-README.md): leaderboard types, rank score, few-shot default.
- [EuroEval methodology](https://github.com/EuroEval/EuroEval/blob/main/src/frontend/md/methodology.md): mean rank score, dense rank, 8,192-token truncation.
- [EuroEval FAQ](https://github.com/EuroEval/EuroEval/blob/main/src/frontend/md/faq.md): what the `(val)` suffix means.
- [EuroEval summarization task](https://github.com/EuroEval/EuroEval/blob/main/src/frontend/md/tasks/summarization.md): chrF3++/chrF4++, wrong-language penalty, 256-token output.
- [EuroEval Swedish datasets (SweDN)](https://github.com/EuroEval/EuroEval/blob/main/src/frontend/md/datasets/swedish.md): DN news, lead paragraph as target.
- [llama-cpp-rs tag 0.1.161](https://github.com/utilityai/llama-cpp-rs/tree/0.1.161): submodule pin `d812350…` and `context/params/get_set.rs` (KV type and FA API).
- [llama.cpp b11429 / v0.6.0](https://github.com/ggml-org/llama.cpp/tree/d81235049384534c167caea52b85a694f6103d14): `src/llama-arch.cpp` (architectures), `src/llama-context.cpp` (quantized V needs FA), `tools/quantize/README.md`.
- [google/gemma-4-12B-it](https://huggingface.co/google/gemma-4-12B-it): vendor language and benchmark claims, Apache-2.0.
- [google/gemma-4-12B-it-qat-q4_0-gguf](https://huggingface.co/google/gemma-4-12B-it-qat-q4_0-gguf): vendor QAT quality claim, no numbers.
- [Qwen/Qwen3.5-9B](https://huggingface.co/Qwen/Qwen3.5-9B): vendor claims (201 languages, multilingual benchmarks), thinking on by default.
- [speakleash/Bielik-11B-v3.2-Instruct](https://huggingface.co/speakleash/Bielik-11B-v3.2-Instruct) and its [GGUF repo](https://huggingface.co/speakleash/Bielik-11B-v3.2-Instruct-GGUF): languages, licence, files; GGUF header read directly.
- [speakleash/Bielik-Minitron-7B-v3.0-Instruct-GGUF](https://huggingface.co/speakleash/Bielik-Minitron-7B-v3.0-Instruct-GGUF): GGUF files and sizes.
- [NbAiLab/borealis2-26b-a4b-preview](https://huggingface.co/NbAiLab/borealis2-26b-a4b-preview) and its [GGUF repo](https://huggingface.co/NbAiLab/borealis2-26b-a4b-preview-gguf): Norwegian target, preview caveats, nb-license-1.0.
- [unsloth/gemma-4-26B-A4B-it-GGUF](https://huggingface.co/unsloth/gemma-4-26B-A4B-it-GGUF), [unsloth/Mistral-Small-3.2-24B-Instruct-2506-GGUF](https://huggingface.co/unsloth/Mistral-Small-3.2-24B-Instruct-2506-GGUF), [unsloth/Qwen3.5-35B-A3B-GGUF](https://huggingface.co/unsloth/Qwen3.5-35B-A3B-GGUF), [unsloth/Nemotron-3-Nano-30B-A3B-GGUF](https://huggingface.co/unsloth/Nemotron-3-Nano-30B-A3B-GGUF), [ggml-org/gpt-oss-20b-GGUF](https://huggingface.co/ggml-org/gpt-oss-20b-GGUF), [mistralai/Ministral-3-14B-Instruct-2512-GGUF](https://huggingface.co/mistralai/Ministral-3-14B-Instruct-2512-GGUF): file lists and sizes from the HF API.
- [AI-Sweden-Models/Llama-3-8B-instruct-Q4_K_M-gguf](https://huggingface.co/AI-Sweden-Models/Llama-3-8B-instruct-Q4_K_M-gguf): GGUF file; header `context_length` 8192.
- [mradermacher/EuroLLM-9B-Instruct-2512-GGUF](https://huggingface.co/mradermacher/EuroLLM-9B-Instruct-2512-GGUF) and [faruk-zahiragic/Apertus-v1.5-8B-GGUF](https://huggingface.co/faruk-zahiragic/Apertus-v1.5-8B-GGUF): community GGUFs.
- [ibm-granite/granite-switch-4.1-8b](https://huggingface.co/ibm-granite/granite-switch-4.1-8b): supported languages (no Swedish).
- [Ryu et al., Segment-level Tree Search for Long Meeting Document Summarization (arXiv 2606.08445)](https://arxiv.org/abs/2606.08445): segment-level beats single-pass on QMSum with 7B–12B models.
- [Chang et al., BooookScore (ICLR 2024, arXiv 2310.00785)](https://arxiv.org/abs/2310.00785): hierarchical merging vs incremental updating.
- [Laskar et al., Building Real-World Meeting Summarization Systems using LLMs (EMNLP 2023 Industry)](https://aclanthology.org/2023.emnlp-industry.33): truncation vs chunking on AMI/ICSI/QMSum; abstract only.
- [Hsieh et al., RULER (arXiv 2404.06654)](https://arxiv.org/abs/2404.06654): effective context is shorter than claimed context.
- [Liu et al., Lost in the Middle (TACL, arXiv 2307.03172)](https://arxiv.org/abs/2307.03172): position effects in long inputs.
- [Kmainasi et al., Native vs Non-Native Language Prompting (arXiv 2409.07054)](https://arxiv.org/abs/2409.07054): English prompts best on average for Arabic tasks.
- [Is Translation All You Need? (arXiv 2403.10258)](https://arxiv.org/abs/2403.10258): native prompts better for culture-dependent tasks; seen only as a search snippet.
- [Marchisio et al., How Does Quantization Affect Multilingual LLMs? (Findings EMNLP 2024)](https://aclanthology.org/2024.findings-emnlp.935/): human evaluation shows larger quantization losses than automatic metrics.
- [localbench (oobabooga): Gemma 4 and Qwen 3.6 with q8_0 and q4_0 KV cache](https://localbench.substack.com/p/kv-cache-quantization-benchmark): **secondary/community**; KV-quant KL divergence, Gemma 4 sensitive.
- [Sweden to develop home-grown AI model in Swedish (The Star, 2026-02-23)](https://www.thestar.com.my/tech/tech-news/2026/02/23/sweden-to-develop-home-grown-ai-model-in-swedish): **secondary**; national Swedish model announced, no weights found.

## Open questions

- No public benchmark covers Swedish meeting transcripts, or ASR-noisy spoken Swedish. SweDN (news lead paragraphs) is only a proxy. A local evaluation on our own meetings with reference summaries (e.g. `D:\sv-bench\meeting`) would be the only direct evidence.
- How much do Q4 / UD-Q4_K_XL / QAT GGUFs lose against the BF16 scores EuroEval reports, specifically for Swedish? No source covers this. The biggest open case is the 24–26B models, which fit only at 3–4 bits.
- Are the Bielik `± 0.00` uncertainties a missing-bootstrap artefact? Does a Polish-focused model hold up on Swedish generation beyond SweDN? Its `skolprov` and `winogrande_sv` scores vary a lot between v3.0, v3.1 and v3.2.
- Does Qwen3.5-9B's EuroEval score, measured as a reasoning model, hold in the app's non-thinking mode?
- Does the English-first-then-translate pipeline help or hurt Swedish summaries compared with summarizing directly in Swedish? No source found.
- Nothing has been verified at runtime on Vulkan: memory fit including compute buffers, speed, and correct output for `llama`/`mistral3`/`gpt-oss` architectures at `b11429`. Every fit figure above is a calculation.
