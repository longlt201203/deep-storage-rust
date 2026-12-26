//! File type families, derived from extensions.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Category {
    Apps,
    Video,
    Images,
    Archives,
    Audio,
    Documents,
    Code,
    Data,
    Other,
}

impl Category {
    pub const COUNT: usize = 9;
    /// Fixed order: colours are assigned by position and never move.
    pub const ALL: [Self; Self::COUNT] = [
        Self::Apps,
        Self::Video,
        Self::Images,
        Self::Archives,
        Self::Audio,
        Self::Documents,
        Self::Code,
        Self::Data,
        Self::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Apps => "Apps & system",
            Self::Video => "Video",
            Self::Images => "Images",
            Self::Archives => "Archives",
            Self::Audio => "Audio",
            Self::Documents => "Documents",
            Self::Code => "Code",
            Self::Data => "Data & disk images",
            Self::Other => "Other",
        }
    }

    /// Keyword used in search (`type:video`).
    pub fn keyword(self) -> &'static str {
        match self {
            Self::Apps => "apps",
            Self::Video => "video",
            Self::Images => "images",
            Self::Archives => "archives",
            Self::Audio => "audio",
            Self::Documents => "documents",
            Self::Code => "code",
            Self::Data => "data",
            Self::Other => "other",
        }
    }

    pub fn from_keyword(word: &str) -> Option<Self> {
        if word.is_empty() {
            return None;
        }
        Self::ALL.into_iter().find(|c| c.keyword().starts_with(word))
    }

    /// `extension` must be lowercase, without the dot.
    pub fn of_extension(extension: &str) -> Self {
        match extension {
            "exe" | "dll" | "sys" | "msi" | "msix" | "appx" | "msp" | "msu" | "cab" | "ocx"
            | "drv" | "cpl" | "scr" | "mui" | "efi" | "winmd" | "cat" | "manifest" | "lib"
            | "node" | "pyd" | "so" | "dylib" | "apk" | "nupkg" | "ttf" | "otf" | "ttc" | "pri"
            | "pak" | "asar" | "wasm" | "jar" | "etl" | "evtx" | "dmp" | "mdmp" => Self::Apps,
            "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" | "flv" | "m4v" | "mpg" | "mpeg"
            | "m2ts" | "mts" | "vob" | "3gp" | "ogv" | "srt" | "braw" | "mxf" => Self::Video,
            "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "tif" | "tiff" | "svg" | "ico"
            | "heic" | "heif" | "avif" | "jxl" | "raw" | "cr2" | "cr3" | "nef" | "arw" | "dng"
            | "orf" | "rw2" | "psd" | "psb" | "ai" | "eps" | "xcf" | "kra" | "dds" | "tga"
            | "exr" | "hdr" | "fig" | "blend" | "fbx" | "obj3d" | "glb" | "gltf" | "stl"
            | "max" | "c4d" => Self::Images,
            "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "lz4" | "lzma"
            | "br" | "arj" | "lzh" | "wim" | "esd" | "whl" | "crate" => Self::Archives,
            "mp3" | "flac" | "wav" | "m4a" | "aac" | "ogg" | "oga" | "opus" | "wma" | "aiff"
            | "aif" | "ape" | "alac" | "mid" | "midi" | "flp" | "als" | "wem" | "bnk" | "sf2"
            | "nki" | "ncw" => Self::Audio,
            "pdf" | "doc" | "docx" | "docm" | "dotx" | "xls" | "xlsx" | "xlsm" | "xlsb"
            | "ppt" | "pptx" | "pptm" | "odt" | "ods" | "odp" | "rtf" | "txt" | "md" | "epub"
            | "mobi" | "azw3" | "djvu" | "csv" | "tsv" | "pst" | "ost" | "eml" | "msg" | "one"
            | "pages" | "numbers" | "key" | "tex" | "chm" | "xps" | "log" => Self::Documents,
            "rs" | "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hxx" | "cs" | "java" | "kt"
            | "kts" | "swift" | "go" | "py" | "pyi" | "pyc" | "ipynb" | "rb" | "php" | "pl"
            | "lua" | "r" | "jl" | "dart" | "scala" | "js" | "mjs" | "cjs" | "ts" | "tsx"
            | "jsx" | "vue" | "svelte" | "html" | "htm" | "css" | "scss" | "less" | "json"
            | "jsonc" | "yaml" | "yml" | "toml" | "xml" | "ini" | "cfg" | "conf" | "sh"
            | "bash" | "ps1" | "psm1" | "bat" | "cmd" | "sql" | "map" | "o" | "obj" | "a"
            | "rlib" | "rmeta" | "pdb" | "ilk" | "class" | "d" | "gradle" | "cmake" | "vcxproj"
            | "csproj" | "sln" | "lock" | "pack" | "idx" | "asm" | "s" | "zig" | "nim"
            | "proto" => Self::Code,
            "db" | "db3" | "sqlite" | "sqlite3" | "mdb" | "accdb" | "mdf" | "ldf" | "ndf"
            | "ibd" | "frm" | "wal" | "ldb" | "sst" | "parquet" | "arrow" | "feather" | "h5"
            | "hdf5" | "npy" | "npz" | "pkl" | "pt" | "pth" | "ckpt" | "safetensors" | "gguf"
            | "onnx" | "bin" | "dat" | "data" | "cache" | "bak" | "tmp" | "iso" | "img"
            | "vhd" | "vhdx" | "avhdx" | "vmdk" | "vdi" | "qcow2" | "ova" | "vsv" | "edb"
            | "bundle" | "assets" | "ress" | "uasset" | "ucas" | "utoc" | "bsa" | "ba2"
            | "vpk" | "rpf" | "forge" | "big" => Self::Data,
            _ => Self::Other,
        }
    }
}
