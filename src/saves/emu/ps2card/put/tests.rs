use super::*;

/// As ps2sdk's memory card driver (mcman) and PCSX2 both list them: the bytes 0x00 to 0x0f, and every 16th.
const LISTED_LOW: [u8; 16] =
    [0x00, 0x87, 0x96, 0x11, 0xa5, 0x22, 0x33, 0xb4, 0xb4, 0x33, 0x22, 0xa5, 0x11, 0x96, 0x87, 0x00];
const LISTED_HIGH: [u8; 16] =
    [0x00, 0xc3, 0xd2, 0x11, 0xe1, 0x22, 0x33, 0xf0, 0xf0, 0x33, 0x22, 0xe1, 0x11, 0xd2, 0xc3, 0x00];

#[test]
fn the_check_data_goes_by_the_consoles_own_table() {
    for b in 0..256 {
        // (Every other one in the list is the two of its halves together.)
        assert_eq!(COLUMNS[b], LISTED_HIGH[b >> 4] ^ LISTED_LOW[b & 15], "{b:#x}");
    }
    // Four in the middle of the list, as they are there.
    assert_eq!([COLUMNS[0x5a], COLUMNS[0x7f], COLUMNS[0x96], COLUMNS[0xc5]], [0x00, 0xf0, 0x00, 0x33]);
}

#[test]
fn the_check_data_of_a_page() {
    let of = |page: &[u8]| check_data(page)[..3].to_vec();
    assert_eq!(of(&[0; PAGE]), [0x77, 0x7f, 0x7f]);
    assert_eq!(of(&[0xff; PAGE]), [0x77, 0x7f, 0x7f]);
    // The first bit of all, and the last one of a part.
    let mut page = [0; PAGE];
    page[0] = 1;
    assert_eq!(check_data(&page), [0x70, 0, 0x7f, 0x77, 0x7f, 0x7f, 0x77, 0x7f, 0x7f, 0x77, 0x7f, 0x7f, 0, 0, 0, 0]);
    page[0] = 0;
    page[127] = 0x80;
    assert_eq!(of(&page), [0x07, 0x7f, 0]);
}
