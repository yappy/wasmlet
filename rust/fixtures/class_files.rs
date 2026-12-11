macro_rules! class_file {
    ($dir:expr, $name:expr) => {
        include_bytes!(concat!("../../res/jclass/", $dir, "/", $name, ".class"))
    };
}

pub const MC_CLASS_FILES: &[&[u8]] = &[
    class_file!("mc2", "CharacterObject"),
    class_file!("mc2", "GameGraphics"),
    class_file!("mc2", "GameKey"),
    class_file!("mc2", "GameMouse"),
    class_file!("mc2", "IdouGamen"),
    class_file!("mc2", "KeyboardMenu"),
    class_file!("mc2", "MainProgram"),
    class_file!("mc2", "MapSystem"),
    class_file!("mc2", "MasaoConstruction"),
];

pub const SAMPLE_CLASS_FILES: &[&[u8]] = &[class_file!("jsample", "Hello")];
