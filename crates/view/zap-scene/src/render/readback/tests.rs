use super::{padded_row, unpad};

#[test]
fn rows_are_padded_to_the_copy_alignment_and_unpadded_back() {
    assert_eq!(padded_row(4), 256);
    assert_eq!(padded_row(256), 256);
    assert_eq!(padded_row(260), 512);
    // Two rows of three RGBA pixels in a 256-byte-per-row copy.
    let mut padded = vec![0xEE; 512];
    for (i, byte) in padded[..12].iter_mut().enumerate() {
        *byte = i as u8;
    }
    for (i, byte) in padded[256..268].iter_mut().enumerate() {
        *byte = 100 + i as u8;
    }
    let pixels = unpad(&padded, 12, 256, 2);
    assert_eq!(pixels.len(), 24);
    assert_eq!(&pixels[..12], &(0..12).collect::<Vec<u8>>()[..]);
    assert_eq!(&pixels[12..], &(100..112).collect::<Vec<u8>>()[..]);
}
