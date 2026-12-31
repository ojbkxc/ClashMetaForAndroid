//! Bounded identity gate for one foreground exit observation, no network dependency.
pub(crate) const EXIT_SCOPE_ERROR: (&str, &str) = (
    "409 Conflict",
    "核心控制接口未验证或已变更，无法检测代理出口",
);

/// Capture the actual owner, confirm controller readback before and after the
/// one fetch, and withhold results if identity or readback changed.
pub(crate) fn confirmed_exit_probe<S: Eq, V: Eq, T>(
    read_scope: impl Fn() -> Option<S>,
    mut verify: impl FnMut(&S) -> Option<V>,
    fetch: impl FnOnce(&S) -> Result<T, &'static str>,
) -> Result<T, (&'static str, &'static str)> {
    let scope = read_scope().ok_or(EXIT_SCOPE_ERROR)?;
    let receipt = verify(&scope).ok_or(EXIT_SCOPE_ERROR)?;
    if read_scope().as_ref() != Some(&scope) {
        return Err(EXIT_SCOPE_ERROR);
    }
    let result = fetch(&scope);
    if read_scope().as_ref() != Some(&scope)
        || verify(&scope).as_ref() != Some(&receipt)
        || read_scope().as_ref() != Some(&scope)
    {
        return Err(EXIT_SCOPE_ERROR);
    }
    result.map_err(|msg| ("502 Bad Gateway", msg))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn absent_or_unverified_scope_never_calls_fetch() {
        let result = confirmed_exit_probe(
            || None::<u16>,
            |_| -> Option<()> { panic!("absent scope verified") },
            |_| -> Result<(), &'static str> { panic!("absent scope queried") },
        );
        assert_eq!(result, Err(EXIT_SCOPE_ERROR));
        let result = confirmed_exit_probe(
            || Some(17890u16),
            |_| None::<()>,
            |_| -> Result<(), &'static str> { panic!("unverified scope queried") },
        );
        assert_eq!(result, Err(EXIT_SCOPE_ERROR));
    }

    #[test]
    fn revalidate_before_fetch_prevents_stale_scope() {
        let scope = Cell::new((1u32, 17890u16));
        let result = confirmed_exit_probe(
            || Some(scope.get()),
            |_| {
                scope.set((2, 17891));
                Some("rule")
            },
            |_| -> Result<(), &'static str> { panic!("retired scope queried") },
        );
        assert_eq!(result, Err(EXIT_SCOPE_ERROR));
    }

    #[test]
    fn exact_recorded_port_once_and_stale_fetch_is_withheld() {
        let scope = Cell::new((1u32, 17890u16));
        let called = Cell::new(0u8);
        let result = confirmed_exit_probe(
            || Some(scope.get()),
            |_| Some("rule"),
            |s| {
                assert_eq!(s.1, 17890);
                called.set(called.get() + 1);
                Ok("fixture")
            },
        );
        assert_eq!(result, Ok("fixture"));
        assert_eq!(called.get(), 1);
        let result = confirmed_exit_probe(
            || Some(scope.get()),
            |_| Some("rule"),
            |s| {
                assert_eq!(s.1, 17890);
                scope.set((2, 17891));
                Ok("fixture")
            },
        );
        assert_eq!(result, Err(EXIT_SCOPE_ERROR));
        let result = confirmed_exit_probe(
            || Some(scope.get()),
            |_| Some("rule"),
            |_| -> Result<(), &'static str> { Err("fixed proxy error") },
        );
        assert_eq!(result, Err(("502 Bad Gateway", "fixed proxy error")));
    }

    #[test]
    fn completion_verification_must_be_present_and_same_mode() {
        let count = Cell::new(0);
        let result = confirmed_exit_probe(
            || Some((1u32, 17890u16)),
            |_| {
                let n = count.get();
                count.set(n + 1);
                (n == 0).then_some("rule")
            },
            |_| Ok("fixture"),
        );
        assert_eq!(result, Err(EXIT_SCOPE_ERROR));
        assert_eq!(count.get(), 2);
        count.set(0);
        let result = confirmed_exit_probe(
            || Some((1u32, 17890u16)),
            |_| {
                let n = count.get();
                count.set(n + 1);
                Some(if n == 0 { "rule" } else { "global" })
            },
            |_| Ok("fixture"),
        );
        assert_eq!(result, Err(EXIT_SCOPE_ERROR));
        assert_eq!(count.get(), 2);
    }

    #[test]
    fn scope_change_during_completion_readback_withholds_result() {
        let owner = Cell::new((1u32, 17890u16));
        let count = Cell::new(0);
        let result = confirmed_exit_probe(
            || Some(owner.get()),
            |_| {
                count.set(count.get() + 1);
                if count.get() == 2 {
                    owner.set((2, 17891));
                }
                Some("rule")
            },
            |_| Ok("fixture"),
        );
        assert_eq!(result, Err(EXIT_SCOPE_ERROR));
    }
}
