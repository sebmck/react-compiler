//! Deterministic allocation-count regression tests for type inference,
//! IIFE inlining, and memo/ref/setState validators.
//!
//! Guards against superlinear allocation growth in `infer_types` on deep chained
//! ternary expressions without relying on wall-clock timers.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, Once, PoisonError};

use oxc_allocator::Allocator;
use oxc_parser::Source;
use oxc_react_compiler::{CompileResult, PluginOptions, compile};
use oxc_semantic::SemanticBuilder;
use oxc_span::SourceType;

static SYSTEM: System = System;
static SERIAL_LOCK: Mutex<()> = Mutex::new(());
static WARMUP_ONCE: Once = Once::new();
static ACTIVE_COUNTERS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static THREAD_COUNTING: Cell<bool> = const { Cell::new(false) };
    static THREAD_ALLOC_OPS: Cell<usize> = const { Cell::new(0) };
    static THREAD_ALLOC_BYTES: Cell<usize> = const { Cell::new(0) };
}

struct CountingAlloc;

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

#[inline]
fn record_thread_alloc(bytes: usize) {
    if ACTIVE_COUNTERS.load(Ordering::Relaxed) != 0 {
        let _ = THREAD_COUNTING.try_with(|active| {
            if active.get() {
                let _ = THREAD_ALLOC_OPS.try_with(|ops| ops.set(ops.get().saturating_add(1)));
                let _ = THREAD_ALLOC_BYTES
                    .try_with(|total| total.set(total.get().saturating_add(bytes)));
            }
        });
    }
}

// SAFETY: Every method delegates directly to `std::alloc::System` with identical
// arguments and preconditions; `const`-initialized TLS updates never allocate or unwind.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record_thread_alloc(layout.size());
        // SAFETY: Caller upholds `GlobalAlloc::alloc` layout invariants.
        unsafe { SYSTEM.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: Caller upholds `GlobalAlloc::dealloc` layout invariants.
        unsafe { SYSTEM.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record_thread_alloc(new_size);
        // SAFETY: Caller upholds `GlobalAlloc::realloc` layout invariants.
        unsafe { SYSTEM.realloc(ptr, layout, new_size) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record_thread_alloc(layout.size());
        // SAFETY: Caller upholds `GlobalAlloc::alloc_zeroed` layout invariants.
        unsafe { SYSTEM.alloc_zeroed(layout) }
    }
}

struct CountGuard;

impl CountGuard {
    fn start() -> Self {
        THREAD_ALLOC_OPS.with(|ops| ops.set(0));
        THREAD_ALLOC_BYTES.with(|bytes| bytes.set(0));
        ACTIVE_COUNTERS.fetch_add(1, Ordering::SeqCst);
        THREAD_COUNTING.with(|active| active.set(true));
        Self
    }

    fn snapshot(&self) -> (usize, usize) {
        (THREAD_ALLOC_OPS.with(Cell::get), THREAD_ALLOC_BYTES.with(Cell::get))
    }
}

impl Drop for CountGuard {
    fn drop(&mut self) {
        THREAD_COUNTING.with(|active| active.set(false));
        ACTIVE_COUNTERS.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Debug, Clone, Copy)]
struct AllocMetrics {
    heap_ops: usize,
    heap_bytes: usize,
}

/// Initialize any one-time `LazyLock`/`OnceLock` tables before measuring so
/// allocation counts are independent of test execution order.
fn warm_up_statics() {
    WARMUP_ONCE.call_once(|| {
        let allocator = Allocator::new_in_parent(&SYSTEM);
        let src =
            "export function Warmup(props: any) { const x = { a: props.a }; return <div>{x.a}</div>; }";
        let parsed = Source::from_str(src, SourceType::tsx().with_module(true), &allocator).parse();
        let semantic =
            SemanticBuilder::new().with_build_nodes(true).build(&parsed.program).semantic;
        let _ = compile(&parsed.program, &semantic, &allocator, PluginOptions::default());
    });
}

fn measure_compile(source: &str, source_type: SourceType, options: PluginOptions) -> AllocMetrics {
    warm_up_statics();
    let allocator = Allocator::new_in_parent(&SYSTEM);
    let parsed = Source::from_str(source, source_type, &allocator).parse();
    assert!(
        parsed.diagnostics.is_empty(),
        "perf fixture must parse cleanly: {:?}",
        parsed.diagnostics
    );
    let semantic = SemanticBuilder::new().with_build_nodes(true).build(&parsed.program).semantic;

    let (result, heap_ops, heap_bytes) = {
        let guard = CountGuard::start();
        let result = compile(&parsed.program, &semantic, &allocator, options);
        let (ops, bytes) = guard.snapshot();
        (result, ops, bytes)
    };

    match result {
        CompileResult::Success { output: Some(_), diagnostics } => {
            assert!(
                diagnostics.is_empty(),
                "perf fixture compiled with unexpected diagnostics: {diagnostics:?}"
            );
        }
        CompileResult::Success { output: None, diagnostics } => {
            panic!("perf fixture did not rewrite (diagnostics: {diagnostics:?})");
        }
        CompileResult::Fatal { diagnostics } => {
            panic!("perf fixture failed compilation: {diagnostics:?}");
        }
    }

    AllocMetrics { heap_ops, heap_bytes }
}

#[expect(clippy::cast_precision_loss)]
fn ratio(large: usize, small: usize) -> f64 {
    (large as f64) / (small.max(1) as f64)
}

/// Component with `depth` chained ternary expressions exercising `infer_types`
/// phi/type-variable DAG scaling.
fn gen_deep_ternary(depth: usize) -> String {
    let mut s = String::from("export function TernaryComponent(props: any) {\n");
    let _ = writeln!(s, "  const acc0 = props.seed;");
    for i in 0..depth {
        let _ = writeln!(
            s,
            "  const acc{} = props.c{i} ? (acc{i} + {i}) : (props.d{i} ? acc{i} : props.f{i});",
            i + 1
        );
    }
    let _ = writeln!(s, "  return <div>{{acc{depth}}}</div>;\n}}");
    s
}

#[test]
fn perf_deep_ternary_linear_type_inference_scaling() {
    let _lock = SERIAL_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let st = SourceType::tsx().with_module(true);

    let tern_10 = measure_compile(&gen_deep_ternary(10), st, PluginOptions::default());
    let tern_40 = measure_compile(&gen_deep_ternary(40), st, PluginOptions::default());
    let ops_r_40 = ratio(tern_40.heap_ops, tern_10.heap_ops);

    let tern_120 = measure_compile(&gen_deep_ternary(120), st, PluginOptions::default());
    let ops_r_120 = ratio(tern_120.heap_ops, tern_40.heap_ops);

    assert!(
        ops_r_40 < 6.0,
        "deep_ternary 10 -> 40 (4x depth) heap-ops scaling exceeded linear bound: {ops_r_40:.2}x ({} -> {} ops, {} -> {} B; expected < 6.0x)",
        tern_10.heap_ops,
        tern_40.heap_ops,
        tern_10.heap_bytes,
        tern_40.heap_bytes,
    );
    assert!(
        ops_r_120 < 4.5 && tern_120.heap_ops < 120_000,
        "deep_ternary 40 -> 120 (3x depth) heap-ops scaling exceeded linear bound: {ops_r_120:.2}x ({} -> {} ops, {} -> {} B; expected < 4.5x and < 120,000 ops)",
        tern_40.heap_ops,
        tern_120.heap_ops,
        tern_40.heap_bytes,
        tern_120.heap_bytes,
    );
}

/// Component with `count` branches and no functions, so only passes that keep a state
/// per basic block grow with it.
fn gen_branches(count: usize) -> String {
    let mut s = String::from("export function Branches(props: any) {\n");
    for i in 0..count {
        let _ = writeln!(s, "  const v{i} = props.a{i} ? props.b{i} : props.c{i};");
    }
    s.push_str("  return <div>");
    for i in 0..count {
        let _ = write!(s, "{{v{i}}}");
    }
    s.push_str("</div>;\n}\n");
    s
}

/// Component with `count` event handlers. They close over variables assigned in branches
/// and reassign one of their own from a callback, which is what
/// `validate_locals_not_reassigned_after_render` follows.
fn gen_handlers(count: usize) -> String {
    let mut s = String::from("export function Handlers(props: any) {\n");
    for i in 0..count {
        let _ = writeln!(s, "  let c{i} = props.a{i};\n  if (props.b{i}) {{ c{i} = props.d{i}; }}");
        let _ = writeln!(
            s,
            "  const f{i} = async (items: any) => {{ let n = 0; items.forEach((x: any) => {{ n += x; }}); await props.e{i}(c{i}, n); }};"
        );
    }
    s.push_str("  return <div>");
    for i in 0..count {
        let _ = write!(s, "<button onClick={{f{i}}}>{{c{i}}}</button>");
    }
    s.push_str("</div>;\n}\n");
    s
}

#[test]
fn perf_effect_inference_state_scaling() {
    let _lock = SERIAL_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let st = SourceType::tsx().with_module(true);

    let small = measure_compile(&gen_branches(50), st, PluginOptions::default());
    let large = measure_compile(&gen_branches(200), st, PluginOptions::default());
    let bytes_ratio = ratio(large.heap_bytes, small.heap_bytes);

    assert!(
        bytes_ratio < 5.0,
        "effect inference 50 -> 200 branches (4x) heap-bytes scaling exceeded linear bound: {bytes_ratio:.2}x ({} -> {} B; expected < 5.0x)",
        small.heap_bytes,
        large.heap_bytes,
    );
}

#[test]
fn perf_reassignment_validation_state_scaling() {
    let _lock = SERIAL_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let st = SourceType::tsx().with_module(true);

    let small = measure_compile(&gen_handlers(15), st, PluginOptions::default());
    let large = measure_compile(&gen_handlers(60), st, PluginOptions::default());
    let ops_ratio = ratio(large.heap_ops, small.heap_ops);
    let bytes_ratio = ratio(large.heap_bytes, small.heap_bytes);

    assert!(
        ops_ratio < 9.0 && bytes_ratio < 9.0,
        "reassignment validation 15 -> 60 handlers (4x) scaling exceeded bound: {ops_ratio:.2}x heap ops ({} -> {}), {bytes_ratio:.2}x heap bytes ({} -> {}); expected < 9.0x for both",
        small.heap_ops,
        large.heap_ops,
        small.heap_bytes,
        large.heap_bytes,
    );
}
