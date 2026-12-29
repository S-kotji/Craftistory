//! Legacy standalone local MCP console entry point for developers.
//! The distributed editor dispatches its own `--mcp` to the same core server.
fn main() {
    std::process::exit(writer_world_core::mcp::run_stdio(std::env::args_os().skip(1)));
}
