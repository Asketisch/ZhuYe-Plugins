//! 容器与应用包解析：ZIP 中央目录、ASAR、二进制 Android XML、plist、.NET 元数据与按需解出。

pub mod asar;
pub mod axml;
pub mod dotnet;
pub mod extract;
pub mod plist;
pub mod zip_dir;
