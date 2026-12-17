use starstar_slicer_gcode::{BGCODE_MAGIC, BGCODE_VERSION, BgcodeChecksum, write_bgcode};

#[test]
fn writes_valid_bgcode_header_and_blocks() {
    let bytes = write_bgcode(
        "Producer=starstar-slicer\n",
        "printer_model=MK4IS\n",
        "layer_height=0.20\n",
        "slicer_version=2.9.7\n",
        "G28\nG1 X10 Y10 E1.0\n",
        BgcodeChecksum::Crc32,
    );
    assert_eq!(&bytes[0..4], &BGCODE_MAGIC);
    assert_eq!(
        u32::from_le_bytes(bytes[4..8].try_into().unwrap()),
        BGCODE_VERSION
    );
    assert_eq!(u16::from_le_bytes(bytes[8..10].try_into().unwrap()), 1);
    assert!(bytes.len() > 64);
}
