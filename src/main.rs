#[cfg(target_arch = "wasm32")]
mod studio;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    hexwire::cli::main()
}

#[cfg(target_arch = "wasm32")]
fn main() {}
