include!(concat!(env!("OUT_DIR"), "/craftguild.rs"));

fn main() -> std::process::ExitCode {
    hibari::cli::run(BUILD_INFO, SBOM)
}
