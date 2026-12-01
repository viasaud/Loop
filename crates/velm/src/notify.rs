//! Alerts as notifications. Only a bundled app may send them.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, MainThreadOnly};
use objc2_foundation::{MainThreadMarker, NSArray, NSDictionary, NSObject, NSObjectProtocol, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent, UNNotification, UNNotificationPresentationOptions,
    UNNotificationRequest, UNNotificationResponse, UNNotificationSettings, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};
use std::cell::RefCell;
use velm_core::insights::Insight;

fn available() -> bool {
    crate::app::bundle_identifier().is_some()
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    struct NotifyDelegate;

    unsafe impl NSObjectProtocol for NotifyDelegate {}

    unsafe impl UNUserNotificationCenterDelegate for NotifyDelegate {
        /// Alerts still show while Velm is the app in front.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            handler: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            handler.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List,));
        }

        /// Clicking an alert opens the window on what the alert is about.
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(&self, _center: &UNUserNotificationCenter, response: &UNNotificationResponse, handler: &block2::DynBlock<dyn Fn()>) {
            let info = response.notification().request().content().userInfo();
            let get = |k: &str| -> Option<String> {
                let key = NSString::from_str(k);
                let v: Option<Retained<AnyObject>> = unsafe { msg_send![&*info, objectForKey: &*key] };
                v.and_then(|o| o.downcast::<NSString>().ok()).map(|s| s.to_string())
            };
            let insight = get("insight").unwrap_or_default();
            let app_id = get("app").filter(|a| !a.is_empty());
            crate::app::post(move |app| {
                app.store.open_alert(&insight, app_id.as_deref());
                app.show_window();
            });
            handler.call(());
        }
    }
);

thread_local! {
    static DELEGATE: RefCell<Option<Retained<NotifyDelegate>>> = const { RefCell::new(None) };
}

pub fn setup() {
    if !available() {
        return;
    }
    let mtm = MainThreadMarker::new().unwrap();
    let d: Retained<NotifyDelegate> = unsafe { msg_send![super(NotifyDelegate::alloc(mtm).set_ivars(())), init] };
    UNUserNotificationCenter::currentNotificationCenter().setDelegate(Some(ProtocolObject::from_ref(&*d)));
    DELEGATE.with(|cell| *cell.borrow_mut() = Some(d));
    refresh_status();
}

/// Reads what System Settings currently allows, which can change behind Velm's back.
pub fn refresh_status() {
    if !available() {
        return;
    }
    let block = block2::RcBlock::new(|settings: std::ptr::NonNull<UNNotificationSettings>| {
        let denied = unsafe { settings.as_ref() }.authorizationStatus() == UNAuthorizationStatus::Denied;
        crate::app::post_send(move |app| {
            if app.store.notifications_denied != denied {
                app.store.notifications_denied = denied;
                app.refresh();
            }
        });
    });
    UNUserNotificationCenter::currentNotificationCenter().getNotificationSettingsWithCompletionHandler(&block);
}

/// Asks macOS for permission. If it is refused, the setting is turned back off so the switch
/// never claims something that isn't happening.
pub fn request_permission() {
    if !available() {
        return;
    }
    let block = block2::RcBlock::new(|granted: objc2::runtime::Bool, _error: *mut objc2_foundation::NSError| {
        let granted = granted.as_bool();
        crate::app::post_send(move |app| {
            app.store.notifications_denied = !granted;
            if !granted {
                app.store.settings.notifications = false;
                app.settings_changed();
            }
        });
    });
    UNUserNotificationCenter::currentNotificationCenter()
        .requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound, &block);
}

pub fn post(insight: &Insight) {
    if !available() {
        return;
    }
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(&insight.title));
    content.setBody(&NSString::from_str(&insight.detail));
    content.setThreadIdentifier(&NSString::from_str(&insight.id));
    let k1 = NSString::from_str("insight");
    let k2 = NSString::from_str("app");
    let v1 = NSString::from_str(&insight.id);
    let v2 = NSString::from_str(insight.app_id.as_deref().unwrap_or(""));
    let info: Retained<NSDictionary<NSString, AnyObject>> =
        NSDictionary::from_slices(&[&*k1, &*k2], &[v1.as_ref() as &AnyObject, v2.as_ref() as &AnyObject]);
    unsafe { content.setUserInfo(&*(Retained::as_ptr(&info) as *const NSDictionary<AnyObject, AnyObject>)) };
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&NSString::from_str(&insight.id), &content, None);
    UNUserNotificationCenter::currentNotificationCenter().addNotificationRequest_withCompletionHandler(&request, None);
}

/// A notification about something that is over is withdrawn.
pub fn withdraw(id: &str) {
    if !available() {
        return;
    }
    let ids = NSArray::from_retained_slice(&[NSString::from_str(id)]);
    UNUserNotificationCenter::currentNotificationCenter().removeDeliveredNotificationsWithIdentifiers(&ids);
}

