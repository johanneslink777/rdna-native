use super::*;

/// A compute list as the host records one: a marker, the command, a
/// barrier of the newer kind.
#[test]
fn the_newer_barrier_bounds_the_commands_in_flight() {
    const MARKER: D3D12_AUTO_BREADCRUMB_OP = D3D12_AUTO_BREADCRUMB_OP_SETMARKER;
    const BARRIER: D3D12_AUTO_BREADCRUMB_OP = D3D12_AUTO_BREADCRUMB_OP_BARRIER;
    let history = [
        MARKER,
        D3D12_AUTO_BREADCRUMB_OP_DISPATCH,
        BARRIER,
        MARKER,
        D3D12_AUTO_BREADCRUMB_OP_EXECUTEINDIRECT,
        BARRIER,
        MARKER,
        D3D12_AUTO_BREADCRUMB_OP_DISPATCH,
        BARRIER,
    ];
    let markers = [(0, "first".to_owned()), (3, "second".to_owned()), (6, "third".to_owned())];
    // Stopped at the barrier behind the indirect execution.
    let text = in_flight(&history, &markers, 5);
    assert!(text.starts_with(", commands 3..6 between its barriers:"), "{text}");
    assert!(text.contains("command 4 (op 5): second"), "{text}");
    assert!(!text.contains("first") && !text.contains("third"), "{text}");
}
