use super::*;

#[test]
fn a_module_needs_its_checksum() {
    let bytes = b"\0asm\x01\0\0\0".as_slice();
    let hash = ContentHash::of(bytes);
    let module = ModuleBytes::verified(bytes, hash).unwrap();
    assert_eq!((module.as_slice(), module.hash()), (bytes, hash));
    let other = ContentHash::of(b"other");
    let error = ModuleBytes::verified(bytes, other).unwrap_err();
    assert!(
        matches!(error.kind(), CodeErrorKind::Checksum { expected, found } if (*expected, *found) == (other, hash))
    );
}

#[test]
fn the_toolchain_clamps_limits() {
    assert_eq!(CodeLimits::default().memory(), 256 << 20);
    let limits = CodeLimits::new(Some(u64::MAX), Some(u64::MAX));
    assert_eq!(limits.fuel(), CodeLimits::MAX_FUEL);
    assert_eq!(limits.memory(), CodeLimits::MAX_MEMORY);
    assert_eq!(CodeLimits::new(Some(5), Some(7)).fuel(), 5);
}

#[test]
fn only_what_every_machine_gives_is_a_result() {
    assert!(CodeError::fuel(1).is_result());
    assert!(CodeError::stack().is_result());
    assert!(!CodeError::interrupted().is_result());
    assert!(!CodeError::host(String::new()).is_result());
}
