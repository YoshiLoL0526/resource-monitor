//! Inicio con Windows mediante la clave `Run` del usuario (sin administrador).

use windows_registry::{CURRENT_USER, Result};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Aquí guarda Windows las entradas desactivadas desde el Administrador de tareas.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const NAME: &str = "ResourceMonitor";

fn command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\"", exe.display()))
}

/// Verdadero si Windows arrancará este mismo ejecutable.
pub fn is_enabled() -> bool {
    enabled(NAME)
}

pub fn set(on: bool) -> Result<()> {
    write(NAME, on)
}

fn enabled(name: &str) -> bool {
    let registered = CURRENT_USER
        .open(RUN)
        .and_then(|key| key.get_string(name))
        .is_ok_and(|value| Some(value) == command());
    // El primer byte es impar cuando la entrada está desactivada.
    let disabled = CURRENT_USER
        .open(APPROVED)
        .and_then(|key| key.get_value(name))
        .is_ok_and(|value| value.first().is_some_and(|b| b % 2 == 1));
    registered && !disabled
}

fn write(name: &str, on: bool) -> Result<()> {
    let key = CURRENT_USER.create(RUN)?;
    if on {
        if let Ok(approved) = CURRENT_USER.options().read().write().open(APPROVED)
            && approved.get_value(name).is_ok()
        {
            approved.remove_value(name)?;
        }
        key.set_string(name, command().unwrap_or_default())
    } else if key.get_value(name).is_ok() {
        key.remove_value(name)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_registry::Type;

    /// Usa un nombre propio para no tocar la entrada real, y la borra al final.
    #[test]
    fn entry_can_be_enabled_and_disabled() {
        let name = format!("ResourceMonitorTest{}", std::process::id());
        assert!(!enabled(&name));
        write(&name, true).unwrap();
        let on = enabled(&name);

        let approved = CURRENT_USER.create(APPROVED).unwrap();
        approved
            .set_bytes(&name, Type::Bytes, &[3, 0, 0, 0])
            .unwrap();
        let blocked = !enabled(&name);
        write(&name, true).unwrap();
        let reenabled = enabled(&name);

        write(&name, false).unwrap();
        let _ = approved.remove_value(&name);
        assert!(on && blocked && reenabled);
        assert!(!enabled(&name));
        write(&name, false).unwrap();
    }
}
