macro_rules! mc2_image {
    ($name:literal) => {
        ($name, include_bytes!(concat!("../../original/mc2/", $name)))
    };
}

pub const MC2_IMAGES: &[(&str, &[u8])] = &[
    mc2_image!("pattern.gif"),
    mc2_image!("title.gif"),
    mc2_image!("ending.gif"),
    mc2_image!("gameover.gif"),
    mc2_image!("chizu.gif"),
];
