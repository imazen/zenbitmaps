pub(super) fn check_delivery<C: zencodec::decode::DecoderConfig>(
    config: C,
    file: &[u8],
    expected: zenpixels::PixelView<'_>,
) {
    use std::borrow::Cow;
    use zencodec::decode::{Decode, DecodeJob};
    use zencodec_io::{CollectSink, drive_from_slice};

    let expected_bytes = expected.as_contiguous_bytes().unwrap();
    let job = || config.clone().job();
    let preflight = job().output_info(file).unwrap();
    assert_eq!(
        (preflight.width, preflight.height),
        (expected.width(), expected.height())
    );
    assert_eq!(&preflight.native_format, expected.format());

    let image = job()
        .decoder(Cow::Borrowed(file), &[])
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(image.pixel_format(), expected.format());
    assert_eq!(
        image.pixels().as_contiguous_bytes().unwrap(),
        expected_bytes
    );

    let mut sink = CollectSink::new();
    let info = job()
        .push_decoder(Cow::Borrowed(file), &mut sink, &[])
        .unwrap();
    assert_eq!(&info.native_format, expected.format());
    assert_eq!(sink.bytes(), expected_bytes);

    for chunk in [1, 17, file.len()] {
        let mut decoder = job().dyn_incremental_decoder(&[]).unwrap();
        let mut sink = CollectSink::new();
        let (info, _) = drive_from_slice(&mut *decoder, file, &mut sink, None, chunk).unwrap();
        assert_eq!(&info.native_format, expected.format());
        assert_eq!(sink.bytes(), expected_bytes);
    }
}
