//! Extension registration for the host bridge ops.

deno_core::extension!(
    wshort_ext,
    ops = [crate::ops::op_wshort_rpc, crate::ops::op_wshort_log],
);
