//! Fork-only manual A/B harness (ignored by default): runs the real summary pipeline
//! (`generate_meeting_summary`, built-in AI sidecar) on a transcript file with summary language `sv`.
//!
//! Env: SV_AB_TRANSCRIPT (input .txt), SV_AB_OUT (output .md), SV_AB_MODEL (e.g. `gemma4:12b-qat`),
//! SV_AB_TEMPLATE (default `standard_meeting`), MEETILY_LLAMA_HELPER (path to llama-helper.exe).
//! Models are read from `%APPDATA%\com.meetily.ai\models\summary`, as in the app.
//! Run: cargo test --release --features vulkan --lib sv_summary_ab -- --ignored --nocapture

use std::path::PathBuf;
use std::time::Instant;

use super::llm_client::LLMProvider;
use super::processor::generate_meeting_summary;
use super::templates;

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

#[tokio::test]
#[ignore]
async fn sv_summary_ab() {
    let transcript = std::fs::read_to_string(env("SV_AB_TRANSCRIPT")).expect("read transcript");
    let model = env("SV_AB_MODEL");
    let template_id = std::env::var("SV_AB_TEMPLATE").unwrap_or_else(|_| "standard_meeting".into());
    // The app points this at its bundled resources; the test uses the source folder.
    templates::set_bundled_templates_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("templates"));
    let template = templates::get_template(&template_id).expect("template");
    let app_data_dir = PathBuf::from(env("APPDATA")).join("com.meetily.ai");
    // Same threshold rule as service.rs for BuiltInAI (context 32768 - 300).
    let token_threshold = 32768 - 300;

    let started = Instant::now();
    let generated = generate_meeting_summary(
        &reqwest::Client::new(),
        &LLMProvider::BuiltInAI,
        &model,
        "",
        &transcript,
        "",
        &template_id,
        &template,
        token_threshold,
        None,
        None,
        None,
        None,
        None,
        Some(&app_data_dir),
        None,
        Some("sv"),
        Some("sv"),
        None,
    )
    .await
    .expect("summary");
    let secs = started.elapsed().as_secs_f64();

    let out = format!(
        "<!-- model={model} template={template_id} seconds={secs:.1} chunks={} -->\n\n{}\n\n<!-- base (cache) markdown -->\n\n{}\n",
        generated.successful_chunk_count, generated.final_markdown, generated.english_markdown
    );
    std::fs::write(env("SV_AB_OUT"), out).expect("write output");
    println!("SV_AB done: {model} in {secs:.1} s");
}
