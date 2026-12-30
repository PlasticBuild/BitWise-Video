use super::*;
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_CHECKED, ODS_DISABLED, ODS_GRAYED, ODS_SELECTED,
    ODT_MENU,
};

thread_local! {static LABELS:std::cell::RefCell<Vec<String>>=const{std::cell::RefCell::new(Vec::new())};}

pub unsafe fn show(
    menu: HMENU,
    flags: u32,
    x: i32,
    y: i32,
    reserved: i32,
    h: HWND,
    rect: *const RECT,
) -> i32 {
    let brush = CreateSolidBrush(rgb(PANEL));
    let mut info: MENUINFO = zeroed();
    info.cbSize = size_of::<MENUINFO>() as u32;
    info.fMask = MIM_BACKGROUND | MIM_STYLE;
    info.hbrBack = brush;
    info.dwStyle = MNS_NOCHECK;
    SetMenuInfo(menu, &info);
    let mut labels = Vec::new();
    for i in 0..GetMenuItemCount(menu).max(0) as u32 {
        let mut item: MENUITEMINFOW = zeroed();
        item.cbSize = size_of::<MENUITEMINFOW>() as u32;
        item.fMask = MIIM_FTYPE | MIIM_STRING;
        if GetMenuItemInfoW(menu, i, 1, &mut item) == 0 {
            continue;
        }
        let mut buf = vec![0; item.cch as usize + 1];
        item.dwTypeData = buf.as_mut_ptr();
        item.cch = buf.len() as u32;
        if GetMenuItemInfoW(menu, i, 1, &mut item) == 0 {
            continue;
        }
        let label = if item.fType & MFT_SEPARATOR != 0 {
            String::new()
        } else {
            String::from_utf16_lossy(&buf[..item.cch as usize]).replace("&&", "&")
        };
        labels.push(label);
        item.fMask = MIIM_FTYPE | MIIM_DATA;
        item.fType |= MFT_OWNERDRAW;
        item.dwItemData = labels.len();
        SetMenuItemInfoW(menu, i, 1, &item);
    }
    let previous = LABELS.replace(labels);
    let result = TrackPopupMenu(menu, flags, x, y, reserved, h, rect);
    LABELS.replace(previous);
    DestroyMenu(menu);
    DeleteObject(brush);
    result
}
pub unsafe fn paint(h: HWND, msg: u32, param: isize) -> bool {
    let scale = GetDpiForWindow(h).max(96) as i32;
    let px = |v: i32| (v * scale + 48) / 96;
    LABELS.with(|cell| {
        let labels = cell.borrow();
        if msg == WM_MEASUREITEM {
            let item = &mut *(param as *mut MEASUREITEMSTRUCT);
            if item.CtlType != ODT_MENU {
                return false;
            }
            let Some(label) = labels.get(item.itemData.wrapping_sub(1)) else {
                return false;
            };
            let dc = GetDC(h);
            let font = ui_font(px(14), true);
            let old = SelectObject(dc, font);
            let mut size = zeroed();
            let text = w(label);
            GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32 - 1, &mut size);
            SelectObject(dc, old);
            DeleteObject(font);
            ReleaseDC(h, dc);
            item.itemWidth = (size.cx + px(52)).clamp(px(160), px(425)) as u32;
            item.itemHeight = px(if label.is_empty() { 8 } else { 34 }) as u32;
        } else {
            let item = &*(param as *const DRAWITEMSTRUCT);
            if item.CtlType != ODT_MENU {
                return false;
            }
            let Some(label) = labels.get(item.itemData.wrapping_sub(1)) else {
                return false;
            };
            let c = Canvas { dc: item.hDC };
            let r = item.rcItem;
            let width = r.right - r.left;
            let height = r.bottom - r.top;
            let saved = SaveDC(c.dc);
            SetBkMode(c.dc, TRANSPARENT as i32);
            let brush = CreateSolidBrush(rgb(PANEL));
            FillRect(c.dc, &r, brush);
            DeleteObject(brush);
            if label.is_empty() {
                c.rect(
                    r.left + px(10),
                    r.top + height / 2,
                    width - px(20),
                    1,
                    LINE,
                    0,
                );
            } else {
                let disabled = item.itemState & (ODS_DISABLED | ODS_GRAYED) != 0;
                let hover = item.itemState & ODS_SELECTED != 0 && !disabled;
                let checked = item.itemState & ODS_CHECKED != 0;
                if hover || checked {
                    c.rect(
                        r.left + px(3),
                        r.top + px(1),
                        width - px(6),
                        height - px(2),
                        if hover { LINE } else { 0x123337 },
                        px(10),
                    );
                }
                let y = r.top + (height - px(14) - 9) / 2;
                if checked {
                    c.text(r.left + px(10), y, px(18), px(14), MINT, "✓", true);
                }
                let left = px(if disabled { 12 } else { 31 });
                c.text(
                    r.left + left,
                    y,
                    width - left - px(10),
                    px(14),
                    if disabled {
                        DIM
                    } else if checked {
                        MINT
                    } else {
                        FG
                    },
                    label,
                    checked,
                );
            }
            RestoreDC(c.dc, saved);
        }
        true
    })
}
