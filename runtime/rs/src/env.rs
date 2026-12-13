pub fn almide_rt_env_args() -> AlmideList<AlmideString> { let __almide_v: AlmideList<String> = { std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect() }; __almide_v.into_almide() }

pub fn almide_rt_env_get(name: &str) -> Option<AlmideString> { let __almide_v: Option<String> = { std::env::var(name).ok() }; __almide_v.into_almide() }

pub fn almide_rt_env___set(name: &str, value: &str) {
    if name.is_empty() || name.contains('=') || name.contains('\0') {
        return;
    }
    if name == "PATH" || (cfg!(windows) && name.eq_ignore_ascii_case("PATH")) {
        let _ = almide_rt_launch_path();
    }
    if value == "\0" {
        std::env::remove_var(name);
    } else if !value.contains('\0') {
        std::env::set_var(name, value);
    }
}

pub fn almide_rt_env___environ() -> AlmideList<AlmideString> {
    let __almide_v: AlmideList<String> = std::env::vars_os()
        .filter_map(|(k, v)| Some(format!("{}={}", k.into_string().ok()?, v.into_string().ok()?)))
        .collect();
    __almide_v.into_almide()
}

pub fn almide_rt_env_cwd() -> Result<AlmideString, AlmideString> {
    let __almide_v: Result<String, AlmideString> = {
        let __almide_r: Result<String, String> = (|| {
            std::env::current_dir()
                .map(|p| p.to_string_lossy().to_string())
                .map_err(|e| e.to_string())
        })();
        __almide_r.map_err(Into::into)
    };
    __almide_v.into_almide()
}


pub fn almide_rt_env_sleep_ms(ms: i64) {
    std::thread::sleep(std::time::Duration::from_millis(ms.max(0) as u64));
}


pub fn almide_rt_env_os() -> AlmideString {
    let __almide_out: String = {
        if cfg!(target_os = "windows") { "windows".to_string() }
        else if cfg!(target_os = "macos") { "macos".to_string() }
        else if cfg!(target_os = "linux") { "linux".to_string() }
        else { "unknown".to_string() }
    };
    __almide_out.into()
}
