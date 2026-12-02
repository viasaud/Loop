//! Small doors to macOS: the native search fields placed in the page, opening and revealing
//! files, the clipboard, and the bundle Velm runs from.

use super::delegate::with_delegate;
use super::App;
use crate::ui::geom::Rect;
use objc2::rc::Retained;
use objc2::{msg_send, sel};
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString, NSSearchField, NSView, NSWorkspace};
use objc2_foundation::{MainThreadMarker, NSArray, NSString, NSURL};

/// The native search fields a page can have, told apart by their tag when they report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchField {
    /// The Apps page's search; Down steps from it into the list.
    AppsSearch = 1,
    /// The Mole page's filter of apps to uninstall.
    MoleFilter = 2,
}

impl SearchField {
    pub(super) fn from_tag(tag: isize) -> Option<SearchField> {
        [SearchField::AppsSearch, SearchField::MoleFilter].into_iter().find(|f| *f as isize == tag)
    }
}

/// A search field that reports every keystroke to the delegate. It is only the text: the page
/// draws Geist's input around it (`widgets::input`), so it has no bezel, background, focus ring
/// or magnifier of its own; its clear button stays, as Geist's clearable input has one.
pub fn make_search_field(placeholder: &str, kind: SearchField) -> Retained<NSSearchField> {
    let mtm = MainThreadMarker::new().unwrap();
    let field = NSSearchField::new(mtm);
    field.setTag(kind as isize);
    field.setSendsSearchStringImmediately(true);
    field.setSendsWholeSearchString(false);
    field.setBezeled(false);
    field.setBordered(false);
    field.setDrawsBackground(false);
    field.setFocusRingType(objc2_app_kit::NSFocusRingType::None);
    if let Some(cell) = field.cell().and_then(|c| c.downcast::<objc2_app_kit::NSSearchFieldCell>().ok()) {
        cell.setSearchButtonCell(None);
    }
    style_search_field(&field, placeholder);
    with_delegate(|d| unsafe {
        field.setTarget(Some(d));
        // The delegate hears the field's arrow keys, so Down can step into the list below.
        let _: () = msg_send![&field, setDelegate: d];
    });
    unsafe { field.setAction(Some(sel!(searchChanged:))) };
    field
}

/// The field's type and colours for the theme on show: Geist's 14-point text in the foreground
/// colour, its placeholder in gray 700.
pub fn style_search_field(field: &NSSearchField, placeholder: &str) {
    use crate::ui::theme::{ds, Typo};
    field.setFont(Some(&crate::ui::font::font(Typo::LABEL_14)));
    field.setTextColor(Some(&ds::GEIST_FOREGROUND.ns()));
    let attributed = crate::ui::paint::attributed(placeholder, Typo::LABEL_14, ds::GRAY_700, None, crate::ui::paint::Align::Left);
    field.setPlaceholderAttributedString(Some(&attributed));
}

/// Places a native view (a text field) inside the page canvas, at a rectangle in its flipped space.
pub fn place_in_page(app: &App, view: &NSView, r: Option<Rect>) {
    let Some(page) = app.window.as_ref().map(|w| &w.page) else { return };
    match r {
        Some(r) => {
            if unsafe { view.superview() }.is_none() {
                page.addSubview(view);
            }
            view.setFrame(r.ns());
            view.setHidden(false);
        }
        None => view.setHidden(true),
    }
}

/// Opens a URL or file with the system.
pub fn open_url(url: &str) {
    if let Some(u) = NSURL::URLWithString(&NSString::from_str(url)) {
        NSWorkspace::sharedWorkspace().openURL(&u);
    }
}

pub fn reveal_in_finder(path: &str) {
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    let urls = NSArray::from_slice(&[&*url]);
    NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&urls);
}

pub fn copy_to_clipboard(text: &str) {
    let pb = NSPasteboard::generalPasteboard();
    pb.clearContents();
    unsafe { pb.setString_forType(&NSString::from_str(text), NSPasteboardTypeString) };
}

/// The bundle's identifier; None for a build run straight from Cargo.
pub fn bundle_identifier() -> Option<String> {
    objc2_foundation::NSBundle::mainBundle().bundleIdentifier().map(|s| s.to_string())
}
