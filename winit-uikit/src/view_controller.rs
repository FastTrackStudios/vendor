use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, available, define_class, msg_send};
use objc2_foundation::{NSObject, NSSet};
use objc2_ui_kit::{
    UIDevice, UIInterfaceOrientationMask, UIPress, UIPressesEvent, UIRectEdge, UIResponder,
    UIStatusBarStyle, UIUserInterfaceIdiom, UIView, UIViewController,
};
use tracing::{debug_span, trace_span};
use winit_core::event::{ElementState, WindowEvent};
use winit_core::keyboard::ModifiersState;

use crate::app_state::{self, EventWrapper};
use crate::key::{self, Pressed};
use crate::window::WinitUIWindow;
use crate::{ScreenEdge, StatusBarStyle, ValidOrientations, WindowAttributesIos};

pub struct ViewControllerState {
    prefers_status_bar_hidden: Cell<bool>,
    preferred_status_bar_style: Cell<UIStatusBarStyle>,
    prefers_home_indicator_auto_hidden: Cell<bool>,
    supported_orientations: Cell<UIInterfaceOrientationMask>,
    preferred_screen_edges_deferring_system_gestures: Cell<UIRectEdge>,
    /// A hardware keyboard's keys held, as they were told to the window.
    held: RefCell<Vec<Pressed>>,
    modifiers: Cell<ModifiersState>,
}

define_class!(
    #[unsafe(super(UIViewController, UIResponder, NSObject))]
    #[name = "WinitUIViewController"]
    #[ivars = ViewControllerState]
    pub(crate) struct WinitViewController;

    /// This documentation attribute makes rustfmt work for some reason?
    impl WinitViewController {
        #[unsafe(method(shouldAutorotate))]
        fn should_autorotate(&self) -> bool {
            let _entered = trace_span!("shouldAutorotate").entered();
            true
        }

        #[unsafe(method(prefersStatusBarHidden))]
        fn prefers_status_bar_hidden(&self) -> bool {
            let _entered = trace_span!("prefersStatusBarHidden").entered();
            self.ivars().prefers_status_bar_hidden.get()
        }

        #[unsafe(method(preferredStatusBarStyle))]
        fn preferred_status_bar_style(&self) -> UIStatusBarStyle {
            let _entered = trace_span!("preferredStatusBarStyle").entered();
            self.ivars().preferred_status_bar_style.get()
        }

        #[unsafe(method(prefersHomeIndicatorAutoHidden))]
        fn prefers_home_indicator_auto_hidden(&self) -> bool {
            let _entered = trace_span!("prefersHomeIndicatorAutoHidden").entered();
            self.ivars().prefers_home_indicator_auto_hidden.get()
        }

        #[unsafe(method(supportedInterfaceOrientations))]
        fn supported_orientations(&self) -> UIInterfaceOrientationMask {
            let _entered = trace_span!("supportedInterfaceOrientations").entered();
            self.ivars().supported_orientations.get()
        }

        #[unsafe(method(preferredScreenEdgesDeferringSystemGestures))]
        fn preferred_screen_edges_deferring_system_gestures(&self) -> UIRectEdge {
            let _entered = trace_span!("preferredScreenEdgesDeferringSystemGestures").entered();
            self.ivars().preferred_screen_edges_deferring_system_gestures.get()
        }

        // A hardware keyboard's keys go to the first responder. With no text
        // field open that is this, which brings no keyboard to the screen.
        #[unsafe(method(canBecomeFirstResponder))]
        fn can_become_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(pressesBegan:withEvent:))]
        fn presses_began(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            let _entered = debug_span!("pressesBegan:withEvent:").entered();
            // Not passed on, a key isn't typed in the field either.
            if !self.keys(presses, ElementState::Pressed) {
                let _: () = unsafe { msg_send![super(self), pressesBegan: presses, withEvent: event] };
            }
        }

        #[unsafe(method(pressesEnded:withEvent:))]
        fn presses_ended(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            let _entered = debug_span!("pressesEnded:withEvent:").entered();
            self.keys(presses, ElementState::Released);
            let _: () = unsafe { msg_send![super(self), pressesEnded: presses, withEvent: event] };
        }

        #[unsafe(method(pressesCancelled:withEvent:))]
        fn presses_cancelled(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            let _entered = debug_span!("pressesCancelled:withEvent:").entered();
            self.keys(presses, ElementState::Released);
            let _: () =
                unsafe { msg_send![super(self), pressesCancelled: presses, withEvent: event] };
        }
    }
);

impl WinitViewController {
    /// The keys of `presses` told to the window; whether all of them were.
    /// Those an open text field types are left for it.
    fn keys(&self, presses: &NSSet<UIPress>, state: ElementState) -> bool {
        let mtm = MainThreadMarker::new().unwrap();
        let Some(view) = self.view() else { return false };
        let Some(window) = view.window().and_then(|window| window.downcast::<WinitUIWindow>().ok())
        else {
            return false;
        };
        let window_id = window.id();
        let typing = view.isFirstResponder();
        let mut all = true;
        let mut events = Vec::new();
        for press in presses {
            let Some(key) = press.key(mtm) else {
                all = false;
                continue;
            };
            let now = Pressed::of(&key);
            if self.ivars().modifiers.replace(now.modifiers) != now.modifiers {
                events.push(WindowEvent::ModifiersChanged(key::told(now.modifiers)));
            }
            let mut held = self.ivars().held.borrow_mut();
            let at = held.iter().position(|held| held.usage == now.usage);
            // A key let go is the one that was told pressed, though Shift went first.
            let told = match state {
                ElementState::Released => at.map(|at| held.swap_remove(at)),
                ElementState::Pressed if typing && now.typed() => None,
                ElementState::Pressed => {
                    if at.is_none() {
                        held.push(now.clone());
                    }
                    Some(now)
                },
            };
            match told {
                Some(key) => events.push(WindowEvent::KeyboardInput {
                    device_id: None,
                    event: key.event(state),
                    is_synthetic: false,
                }),
                None => all = false,
            }
        }
        app_state::handle_nonuser_events(
            mtm,
            events.into_iter().map(|event| EventWrapper::Window { window_id, event }),
        );
        all
    }

    pub(crate) fn set_prefers_status_bar_hidden(&self, val: bool) {
        self.ivars().prefers_status_bar_hidden.set(val);
        self.setNeedsStatusBarAppearanceUpdate();
    }

    pub(crate) fn set_preferred_status_bar_style(&self, val: StatusBarStyle) {
        let val = match val {
            StatusBarStyle::Default => UIStatusBarStyle::Default,
            StatusBarStyle::LightContent => UIStatusBarStyle::LightContent,
            StatusBarStyle::DarkContent => UIStatusBarStyle::DarkContent,
        };
        self.ivars().preferred_status_bar_style.set(val);
        self.setNeedsStatusBarAppearanceUpdate();
    }

    pub(crate) fn set_prefers_home_indicator_auto_hidden(&self, val: bool) {
        self.ivars().prefers_home_indicator_auto_hidden.set(val);
        if available!(ios = 11.0, visionos = 1.0) {
            self.setNeedsUpdateOfHomeIndicatorAutoHidden();
        } else {
            tracing::warn!(
                "`setNeedsUpdateOfHomeIndicatorAutoHidden` requires iOS 11.0+ or visionOS. \
                 Ignoring"
            );
        }
    }

    pub(crate) fn set_preferred_screen_edges_deferring_system_gestures(&self, val: ScreenEdge) {
        let val = {
            assert_eq!(val.bits() & !ScreenEdge::ALL.bits(), 0, "invalid `ScreenEdge`");
            UIRectEdge(val.bits().into())
        };
        self.ivars().preferred_screen_edges_deferring_system_gestures.set(val);
        if available!(ios = 11.0, visionos = 1.0) {
            self.setNeedsUpdateOfScreenEdgesDeferringSystemGestures();
        } else {
            tracing::warn!(
                "`setNeedsUpdateOfScreenEdgesDeferringSystemGestures` requires iOS 11.0+ or \
                 visionOS. Ignoring"
            );
        }
    }

    pub(crate) fn set_supported_interface_orientations(
        &self,
        mtm: MainThreadMarker,
        valid_orientations: ValidOrientations,
    ) {
        let mask = match (valid_orientations, UIDevice::currentDevice(mtm).userInterfaceIdiom()) {
            (ValidOrientations::LandscapeAndPortrait, UIUserInterfaceIdiom::Phone) => {
                UIInterfaceOrientationMask::AllButUpsideDown
            },
            (ValidOrientations::LandscapeAndPortrait, _) => UIInterfaceOrientationMask::All,
            (ValidOrientations::Landscape, _) => UIInterfaceOrientationMask::Landscape,
            (ValidOrientations::Portrait, UIUserInterfaceIdiom::Phone) => {
                UIInterfaceOrientationMask::Portrait
            },
            (ValidOrientations::Portrait, _) => {
                UIInterfaceOrientationMask::Portrait
                    | UIInterfaceOrientationMask::PortraitUpsideDown
            },
        };
        self.ivars().supported_orientations.set(mask);
        #[allow(deprecated)]
        UIViewController::attemptRotationToDeviceOrientation(mtm);
    }

    pub(crate) fn new(
        mtm: MainThreadMarker,
        ios_attributes: &WindowAttributesIos,
        view: &UIView,
    ) -> Retained<Self> {
        // These are set properly below, we just to set them to something in the meantime.
        let this = mtm.alloc().set_ivars(ViewControllerState {
            prefers_status_bar_hidden: Cell::new(false),
            preferred_status_bar_style: Cell::new(UIStatusBarStyle::Default),
            prefers_home_indicator_auto_hidden: Cell::new(false),
            supported_orientations: Cell::new(UIInterfaceOrientationMask::All),
            preferred_screen_edges_deferring_system_gestures: Cell::new(UIRectEdge::empty()),
            held: RefCell::new(Vec::new()),
            modifiers: Cell::new(ModifiersState::empty()),
        });
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };

        this.set_prefers_status_bar_hidden(ios_attributes.prefers_status_bar_hidden);

        this.set_preferred_status_bar_style(ios_attributes.preferred_status_bar_style);

        this.set_supported_interface_orientations(mtm, ios_attributes.valid_orientations);

        this.set_prefers_home_indicator_auto_hidden(ios_attributes.prefers_home_indicator_hidden);

        this.set_preferred_screen_edges_deferring_system_gestures(
            ios_attributes.preferred_screen_edges_deferring_system_gestures,
        );

        this.setView(Some(view));

        this
    }
}
