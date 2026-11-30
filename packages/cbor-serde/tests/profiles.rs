#![cfg(feature = "serde")]

use pn_cbor_serde::{DecodeError, ErrorKind, Frame, Limits, Mode, NonePolicy, Profile, Repr, from_slice, to_slice};

fn limits() -> Limits {
    Limits {
        bytes: 128,
        items: 32,
        depth: 8,
        scratch: 1024,
        work: 512,
    }
}

/// General spelling accepts a wider head while canonical spelling refuses it.
/// ´test:integration:strict-and-general´
#[test]
fn strict_and_general() {
    let canonical = Profile::new(Mode::Canonical, Repr::Array, NonePolicy::Explicit);
    let general = Profile::new(Mode::General, Repr::Array, NonePolicy::Explicit);
    let mut frames = [Frame::empty(); 16];
    assert_eq!(
        from_slice::<u8>(&[0x18, 0x01], &general, &mut frames, limits()).expect("wide one"),
        1
    );
    assert_eq!(
        from_slice::<u8>(&[0x18, 0x01], &canonical, &mut frames, limits())
            .expect_err("nonpreferred")
            .kind(),
        ErrorKind::Canonical
    );
    assert_eq!(
        from_slice::<u8>(&[0x01, 0x02], &general, &mut frames, limits())
            .expect_err("trailing")
            .kind(),
        ErrorKind::Canonical
    );
    assert_eq!(
        from_slice::<u8>(&[0x18], &general, &mut frames, limits())
            .expect_err("truncated")
            .kind(),
        ErrorKind::Canonical
    );
    assert_eq!(
        from_slice::<u8>(&[0xff], &general, &mut frames, limits())
            .expect_err("break")
            .kind(),
        ErrorKind::Canonical
    );
    for error in [
        from_slice::<&str>(&[0x7f, 0x61, b'a', 0xff], &general, &mut frames, limits()).expect_err("chunked text"),
        from_slice::<&[u8]>(&[0x5f, 0x41, b'a', 0xff], &general, &mut frames, limits()).expect_err("chunked bytes"),
    ] {
        assert_eq!(error.kind(), ErrorKind::Unsupported);
        assert_eq!(error.offset(), Some(0));
        assert!(matches!(
            error.decode_cause(),
            Some(DecodeError::IndefiniteLength { offset: 0 })
        ));
    }
}

/// Scalar admission differs by profile while preserving the unsigned boundary.
/// ´test:integration:scalar-boundary´
#[test]
fn scalar_boundary() {
    let canonical = Profile::new(Mode::Canonical, Repr::Array, NonePolicy::Explicit);
    let general = Profile::new(Mode::General, Repr::Array, NonePolicy::Explicit);
    let mut out = [0u8; 32];
    let mut frames = [Frame::empty(); 4];
    let used = to_slice(&u64::MAX, &canonical, &mut out, &mut frames, limits()).expect("unsigned");
    assert_eq!(&out[..used], &[0x1b, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
    assert_eq!(
        from_slice::<u64>(&out[..used], &canonical, &mut frames, limits()).expect("read"),
        u64::MAX
    );
    assert_eq!(
        to_slice(&-1i64, &canonical, &mut out, &mut frames, limits())
            .expect_err("signed")
            .kind(),
        ErrorKind::Unsupported
    );
    let used = to_slice(&-1i64, &general, &mut out, &mut frames, limits()).expect("signed general");
    assert_eq!(&out[..used], &[0x20]);
    assert_eq!(
        from_slice::<i64>(&out[..used], &general, &mut frames, limits()).expect("read"),
        -1
    );
    let used = to_slice(&1.0f64, &general, &mut out, &mut frames, limits()).expect("finite float");
    assert_eq!(&out[..used], &[0xf9, 0x3c, 0x00]);
    assert_eq!(
        from_slice::<f64>(&out[..used], &general, &mut frames, limits()).expect("float read"),
        1.0
    );
    assert_eq!(
        to_slice(&1.0f64, &canonical, &mut out, &mut frames, limits())
            .expect_err("canonical float")
            .kind(),
        ErrorKind::Unsupported
    );
    assert_eq!(
        to_slice(&f64::INFINITY, &general, &mut out, &mut frames, limits())
            .expect_err("nonfinite")
            .kind(),
        ErrorKind::Unsupported
    );
    assert_eq!(
        to_slice(&'x', &general, &mut out, &mut frames, limits())
            .expect_err("char")
            .kind(),
        ErrorKind::Unsupported
    );
    for bytes in [&[0xc0, 0x00][..], &[0xe0][..], &[0xf9, 0x3c, 0x00][..]] {
        let error = from_slice::<u8>(bytes, &canonical, &mut frames, limits()).expect_err("unsupported scalar or tag");
        assert_eq!(error.kind(), ErrorKind::Unsupported);
        assert_eq!(error.offset(), Some(0));
        assert!(matches!(
            error.decode_cause(),
            Some(DecodeError::TransportValue { offset: 0 })
        ));
    }
    assert_eq!(
        from_slice::<()>(&[0xf6], &canonical, &mut frames, limits()).expect("null"),
        ()
    );
}
