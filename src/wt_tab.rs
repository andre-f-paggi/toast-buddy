use windows::core::BOOL;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::Variant::{VARENUM, VT_I4};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationSelectionItemPattern,
    TreeScope_Descendants, UIA_ControlTypePropertyId,
    UIA_SelectionItemPatternId, UIA_TabItemControlTypeId,
};
use crate::logger::log;

#[derive(Debug, Clone)]
pub struct TabSnapshot {
    pub name:  String,
    pub index: i32,
}

impl std::fmt::Display for TabSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[idx={} name={:?}]", self.index, self.name)
    }
}

fn make_automation() -> windows::core::Result<IUIAutomation> {
    unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
}

fn i4_variant(value: i32) -> VARIANT {
    let mut v = VARIANT::default();
    unsafe {
        // VARIANT's inner union holds a ManuallyDrop<VARIANT_0_0>; the &mut *
        // pattern invokes DerefMut so we can write through it.
        let inner = &mut *v.Anonymous.Anonymous;
        inner.vt = VARENUM(VT_I4.0 as u16);
        inner.Anonymous.lVal = value;
    }
    v
}

pub fn capture_active_tab(hwnd: HWND) -> Option<TabSnapshot> {
    if hwnd == HWND::default() { return None; }
    unsafe {
        let automation = make_automation().ok()?;
        let root = automation.ElementFromHandle(hwnd).ok()?;

        let tab_item_type = i4_variant(UIA_TabItemControlTypeId.0);
        let cond = automation
            .CreatePropertyCondition(UIA_ControlTypePropertyId, &tab_item_type)
            .ok()?;

        let tabs = root.FindAll(TreeScope_Descendants, &cond).ok()?;
        let count = tabs.Length().ok()?;

        for i in 0..count {
            let tab = tabs.GetElement(i).ok()?;
            let pattern: IUIAutomationSelectionItemPattern = tab
                .GetCurrentPatternAs(UIA_SelectionItemPatternId)
                .ok()?;
            if pattern.CurrentIsSelected().ok()? == BOOL(1) {
                let name = tab.CurrentName().ok()?.to_string();
                return Some(TabSnapshot { name, index: i });
            }
        }
        log(&format!("capture_active_tab: no selected TabItem among {count}"));
    }
    None
}

pub fn select_tab(hwnd: HWND, snapshot: &TabSnapshot) -> bool {
    if hwnd == HWND::default() { return false; }
    unsafe {
        let Ok(automation) = make_automation() else { return false; };
        let Ok(root) = automation.ElementFromHandle(hwnd) else { return false; };

        let tab_item_type = i4_variant(UIA_TabItemControlTypeId.0);
        let Ok(cond) = automation.CreatePropertyCondition(UIA_ControlTypePropertyId, &tab_item_type)
        else { return false; };

        let Ok(tabs) = root.FindAll(TreeScope_Descendants, &cond) else { return false; };
        let Ok(count) = tabs.Length() else { return false; };

        let mut target = None;
        if !snapshot.name.is_empty() {
            for i in 0..count {
                if let Ok(tab) = tabs.GetElement(i) {
                    if let Ok(n) = tab.CurrentName() {
                        if n.to_string() == snapshot.name {
                            target = Some(tab);
                            break;
                        }
                    }
                }
            }
        }
        if target.is_none() && snapshot.index >= 0 && snapshot.index < count {
            target = tabs.GetElement(snapshot.index).ok();
        }

        let Some(tab) = target else {
            log(&format!("select_tab: no match for {snapshot} among {count}"));
            return false;
        };

        let Ok(pattern): Result<IUIAutomationSelectionItemPattern, _> =
            tab.GetCurrentPatternAs(UIA_SelectionItemPatternId) else { return false; };

        if pattern.Select().is_ok() {
            log(&format!("select_tab: selected {snapshot}"));
            return true;
        }
    }
    false
}
