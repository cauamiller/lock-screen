use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::*;
use windows::Win32::Security::*;
use windows::Win32::Storage::EnhancedStorage::PKEY_EdgeGesture_DisableTouchWhenFullscreen;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::*;

/// Tira do próprio usuário (não elevado) o direito de encerrar este processo,
/// então o Gerenciador de Tarefas sem admin recebe "Acesso negado".
pub fn protect_process() {
    unsafe {
        let mut psd = PSECURITY_DESCRIPTOR::default();
        let sddl = w!("D:P(A;;GA;;;SY)(A;;0x101000;;;WD)(A;;0x101000;;;OW)");
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl, SDDL_REVISION_1, &mut psd, None).is_err() {
            return;
        }
        let mut present = BOOL(0);
        let mut defaulted = BOOL(0);
        let mut dacl: *mut ACL = std::ptr::null_mut();
        if GetSecurityDescriptorDacl(psd, &mut present, &mut dacl, &mut defaulted).is_ok() {
            let _ = SetSecurityInfo(
                GetCurrentProcess(),
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(dacl),
                None,
            );
        }
        let _ = LocalFree(Some(HLOCAL(psd.0)));
    }
}

/// true quando a área de trabalho normal do usuário está recebendo entrada.
/// Ctrl+Alt+Del, tela de bloqueio e UAC trocam para outra área (Winlogon).
pub fn input_desktop_is_default() -> bool {
    unsafe {
        let Ok(h) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_ACCESS_FLAGS(DESKTOP_READOBJECTS.0)) else {
            return false;
        };
        let mut buf = [0u16; 64];
        let mut needed = 0u32;
        let ok = GetUserObjectInformationW(
            HANDLE(h.0),
            UOI_NAME,
            Some(buf.as_mut_ptr() as *mut _),
            (buf.len() * 2) as u32,
            Some(&mut needed),
        )
        .is_ok();
        let _ = CloseDesktop(h);
        if !ok {
            return false;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len]).eq_ignore_ascii_case("Default")
    }
}

pub struct VDesk(Option<IVirtualDesktopManager>);

impl VDesk {
    pub fn new() -> Self {
        unsafe { VDesk(CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL).ok()) }
    }

    /// false se o usuário trocou de área de trabalho virtual (overlay ficou pra trás).
    pub fn on_current(&self, hwnd: windows::Win32::Foundation::HWND) -> bool {
        match &self.0 {
            Some(m) => unsafe { m.IsWindowOnCurrentVirtualDesktop(hwnd).map(|b| b.as_bool()).unwrap_or(true) },
            None => true,
        }
    }
}

/// Desliga os gestos de borda da tela de toque enquanto a janela estiver em tela cheia.
pub fn disable_edge_gestures(hwnd: windows::Win32::Foundation::HWND) {
    unsafe {
        let store: Result<IPropertyStore> = SHGetPropertyStoreForWindow(hwnd);
        if let Ok(store) = store {
            let v = PROPVARIANT::from(true);
            let _ = store.SetValue(&PKEY_EdgeGesture_DisableTouchWhenFullscreen, &v);
            let _ = store.Commit();
        }
    }
}
