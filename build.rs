// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=assets/data_anvil.ico");
        let mut res = winres::WindowsResource::new();
        res.set_icon("assets/data_anvil.ico");
        res.set("ProductName", "DataAnvil");
        res.set("FileDescription", "DataAnvil — Universal Database Studio");
        res.set("CompanyName", "Sudesh");
        res.set("LegalCopyright", "Copyright (c) 2026 Sudesh (MIT License)");
        res.set("OriginalFilename", "data_anvil.exe");
        res.set("InternalName", "data_anvil");
        if let Err(e) = res.compile() {
            println!("cargo:warning=Windows resource embedding skipped: {}", e);
        }
    }
}
