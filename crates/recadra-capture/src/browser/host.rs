//! The thread that owns a web view.

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use recadra_core::{Context, Error, ErrorKind, InputStatus, Result, Size};
use recadra_scenes::source::BrowserSettings;
use recadra_video::Gpu;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Graphics::Capture::GraphicsCaptureItem;
use windows::System::DispatcherQueueController;
use windows::UI::Composition::{Compositor, ContainerVisual};
use windows::Win32::Foundation::{E_INVALIDARG, E_POINTER, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR, w};
use windows_numerics::Vector2;

use super::{Shared, rules};
use crate::GraphicsCapture;

/// How long the web view may take to start.
const START: Duration = Duration::from_secs(30);

/// A page is shown when it is complete, or after this time with everything that is there.
const SLOW: Duration = Duration::from_secs(5);

/// How long to wait until a page has drawn itself. Pages that are busy may need longer and
/// are then shown as they are.
const DRAW: Duration = Duration::from_secs(3);

/// A page that has worked for this time starts again with short pauses when it fails.
const STABLE: Duration = Duration::from_secs(60);

/// Position outside of all displays, where Windows also puts minimized windows.
const FAR_AWAY: i32 = -32000;

/// All pages share one browser process, so these have to be the same for all. Menus must not
/// open windows of their own. Videos start without a click, because nobody can click. The
/// voice of Windows would speak even though the page is muted. The browser must not repeat
/// failed pages by itself, because it hides the reason when it does.
const ARGUMENTS: &str = "--disable-features=msWebOOUI,msPdfOOUI --disable-auto-reload \
                         --autoplay-policy=no-user-gesture-required --disable-speech-api";

/// What the web view reports. Its callbacks only send these, and the loop handles them.
enum Event {
    Started(u64),
    /// The text of the page is there, but maybe not its pictures.
    Document(u64),
    Finished {
        id: u64,
        problem: Option<String>,
        /// Something has stopped the navigation, often the page itself.
        stopped: bool,
    },
    /// The address has led to a file, which was refused.
    File,
    Drawn(u32),
    Ended(COREWEBVIEW2_PROCESS_FAILED_KIND),
}

#[derive(Clone, Copy)]
enum Timer {
    Slow = 1,
    Draw,
    Retry,
}

/// Runs a page until it is closed. An error means that a new web view is needed.
pub fn run(shared: &Arc<Shared>, gpu: &Gpu, data: &Path) -> Result<()> {
    let _apartment = Apartment::enter()?;
    let _queue = Queue::create()?;
    let window = Window::create(shared)?;
    let (events, received) = channel();
    let mut page = Page::open(shared, gpu, window.handle, data, events)?;
    let mut open = page.follow()?;
    if open {
        page.load()?;
    }
    let mut message = MSG::default();
    while open {
        // SAFETY: waits for messages of this thread.
        if !unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
            break;
        }
        match message.message {
            WM_APP if message.hwnd == window.handle => open = page.follow()?,
            WM_TIMER if message.hwnd == window.handle => page.elapsed(message.wParam.0)?,
            // SAFETY: a message for the web view, which has windows of its own.
            _ => _ = unsafe { DispatchMessageW(&message) },
        }
        while let Ok(event) = received.try_recv() {
            page.handle(event)?;
        }
    }
    Ok(())
}

/// WebView2 and the compositor need a thread of this kind.
struct Apartment;

impl Apartment {
    fn enter() -> Result<Self> {
        // SAFETY: the thread is new. Every success is undone once.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: belongs to `enter`. All interfaces of the thread are gone by now.
        unsafe { CoUninitialize() };
    }
}

/// Through this queue the compositor sends its changes to Windows.
struct Queue(DispatcherQueueController);

impl Queue {
    fn create() -> Result<Self> {
        let options = DispatcherQueueOptions {
            dwSize: size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_NONE,
        };
        // SAFETY: plain call with a complete structure.
        Ok(Self(unsafe { CreateDispatcherQueueController(options) }?))
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        let Ok(end) = self.0.ShutdownQueueAsync() else {
            return;
        };
        // The queue ends through messages of this thread. 0 means that it has not ended yet.
        let started = Instant::now();
        while end.Status().is_ok_and(|s| s.0 == 0) && started.elapsed() < Duration::from_secs(1) {
            handle_messages();
        }
    }
}

/// Waits a moment for messages of this thread and handles them.
fn handle_messages() {
    let mut message = MSG::default();
    // SAFETY: only messages of this thread.
    unsafe {
        MsgWaitForMultipleObjects(None, false, 20, QS_ALLINPUT);
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&message);
        }
    }
}

/// Waits for the result of a callback, which comes as a message.
fn wait<T>(results: &Receiver<windows::core::Result<T>>, shared: &Shared) -> Result<T> {
    let started = Instant::now();
    loop {
        match results.try_recv() {
            Ok(result) => return Ok(result?),
            Err(TryRecvError::Disconnected) => {
                return Err(Error::internal("The browser for web pages did not start."));
            }
            Err(TryRecvError::Empty) => {}
        }
        if shared.wanted.lock().closed {
            return Err(Error::new(ErrorKind::Cancelled, "The page was closed."));
        }
        if started.elapsed() > START {
            return Err(Error::new(
                ErrorKind::Timeout,
                "The browser for web pages did not start in time.",
            ));
        }
        handle_messages();
    }
}

/// The owner of a web view, which is never shown. WebView2 lays a window of its own over the
/// place of its owner. Nobody can see that one, but it could catch the mouse, so the place is
/// outside of all displays.
struct Window {
    handle: HWND,
    shared: Arc<Shared>,
}

unsafe extern "system" fn window_proc(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // Only this thread closes the window, together with the page.
        WM_CLOSE => LRESULT(0),
        // SAFETY: passes the message on to Windows.
        _ => unsafe { DefWindowProcW(w, msg, wp, lp) },
    }
}

impl Window {
    fn create(shared: &Arc<Shared>) -> Result<Self> {
        // SAFETY: creates a window with a class of this program.
        let handle = unsafe {
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: GetModuleHandleW(None)?.into(),
                lpszClassName: w!("RecadraPage"),
                ..Default::default()
            };
            // Fails for all pages but the first, because the class exists already.
            RegisterClassW(&class);
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class.lpszClassName,
                PCWSTR::null(),
                WS_POPUP,
                FAR_AWAY,
                FAR_AWAY,
                0,
                0,
                None,
                None,
                Some(class.hInstance),
                None,
            )?
        };
        *shared.window.lock() = Some(handle.0 as isize);
        Ok(Self {
            handle,
            shared: shared.clone(),
        })
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        *self.shared.window.lock() = None;
        // SAFETY: a window of this thread.
        let _ = unsafe { DestroyWindow(self.handle) };
    }
}

struct Page<'a> {
    shared: &'a Shared,
    gpu: &'a Gpu,
    window: HWND,
    /// The web view draws into this visual.
    visual: ContainerVisual,
    controller: ICoreWebView2Controller3,
    view: ICoreWebView2,
    events: Sender<Event>,
    /// What the page has already got from the program.
    settings: BrowserSettings,
    visible: bool,
    shows: u32,
    /// The newest navigation that was not refused.
    navigation: Option<u64>,
    document: bool,
    late: bool,
    loaded: bool,
    /// The page has started the navigation by itself. If it leads nowhere, the page stays.
    by_page: bool,
    loaded_at: Option<Instant>,
    problem: Option<String>,
    failures: usize,
    /// Number of the newest request to draw.
    draws: u32,
}

impl Drop for Page<'_> {
    fn drop(&mut self) {
        // SAFETY: valid interface of this thread. Ends the processes of the page.
        let _ = unsafe { self.controller.Close() };
    }
}

impl<'a> Page<'a> {
    fn open(
        shared: &'a Shared,
        gpu: &'a Gpu,
        window: HWND,
        data: &Path,
        events: Sender<Event>,
    ) -> Result<Self> {
        let visual = Compositor::new()?.CreateContainerVisual()?;
        let environment = open_environment(data, shared)
            .context("The browser for web pages (WebView2) did not start.")?;
        let composition = open_controller(&environment, window, shared)
            .context("The browser for web pages (WebView2) did not start.")?;
        // SAFETY: valid interfaces, used on the thread that they belong to.
        let (controller, view) = unsafe {
            composition.SetRootVisualTarget(&visual)?;
            let controller: ICoreWebView2Controller3 = composition.cast()?;
            // Without a background, so that the scene is visible through the page.
            controller.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR::default())?;
            // One pixel of the page is one pixel of the picture on every display.
            controller.SetBoundsMode(COREWEBVIEW2_BOUNDS_MODE_USE_RAW_PIXELS)?;
            controller.SetShouldDetectMonitorScaleChanges(false)?;
            controller.SetRasterizationScale(1.0)?;
            controller.SetIsVisible(false)?;
            let view = controller.CoreWebView2()?;
            (controller, view)
        };
        let page = Self {
            shared,
            gpu,
            window,
            visual,
            controller,
            view,
            events,
            settings: BrowserSettings {
                url: String::new(),
                size: Size::default(),
                ..Default::default()
            },
            visible: false,
            shows: 0,
            navigation: None,
            document: false,
            late: false,
            loaded: false,
            by_page: false,
            loaded_at: None,
            problem: None,
            failures: 0,
            draws: 0,
        };
        // A page is only opened if all limits are in place.
        restrict(&page.view).context(
            "Web pages need a newer version of WebView2. Windows installs it by itself.",
        )?;
        page.forbid_windows()?;
        page.listen()?;
        Ok(page)
    }

    fn forbid_windows(&self) -> Result<()> {
        let (tx, rx) = channel();
        let added = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(
            move |result, _| {
                let _ = tx.send(result);
                Ok(())
            },
        ));
        // SAFETY: valid interface of this thread.
        unsafe {
            self.view
                .AddScriptToExecuteOnDocumentCreated(&HSTRING::from(rules::NO_WINDOWS), &added)
        }?;
        wait(&rx, self.shared)
    }

    /// Sends the events that decide what is shown.
    fn listen(&self) -> Result<()> {
        let token = &mut 0;
        // SAFETY: valid interfaces of this thread. The callbacks only use their arguments.
        unsafe {
            let events = self.events.clone();
            self.view.add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                    let args = given(args)?;
                    let (mut id, mut address) = (0, PWSTR::null());
                    args.NavigationId(&mut id)?;
                    args.Uri(&mut address)?;
                    if rules::is_web_address(&take_pwstr(address)) {
                        let _ = events.send(Event::Started(id));
                        return Ok(());
                    }
                    args.SetCancel(true)
                })),
                token,
            )?;
            let events = self.events.clone();
            self.view.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                    let args: ICoreWebView2NavigationCompletedEventArgs2 = given(args)?.cast()?;
                    let (mut id, mut success, mut http) = (0, Default::default(), 0);
                    let mut error = Default::default();
                    args.NavigationId(&mut id)?;
                    args.IsSuccess(&mut success)?;
                    args.HttpStatusCode(&mut http)?;
                    args.WebErrorStatus(&mut error)?;
                    let _ = events.send(Event::Finished {
                        id,
                        problem: rules::problem(success.as_bool(), http, error),
                        stopped: http < 400
                            && error == COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED,
                    });
                    Ok(())
                })),
                token,
            )?;
            let events = self.events.clone();
            let view: ICoreWebView2_4 = self.view.cast()?;
            view.add_DOMContentLoaded(
                &DOMContentLoadedEventHandler::create(Box::new(move |_, args| {
                    let mut id = 0;
                    given(args)?.NavigationId(&mut id)?;
                    let _ = events.send(Event::Document(id));
                    Ok(())
                })),
                token,
            )?;
            let events = self.events.clone();
            view.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                    let args = given(args)?;
                    args.SetCancel(true)?;
                    args.SetHandled(true)?;
                    let _ = events.send(Event::File);
                    Ok(())
                })),
                token,
            )?;
            let events = self.events.clone();
            self.view.add_ProcessFailed(
                &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                    let mut kind = Default::default();
                    given(args)?.ProcessFailedKind(&mut kind)?;
                    let _ = events.send(Event::Ended(kind));
                    Ok(())
                })),
                token,
            )?;
        }
        Ok(())
    }

    /// Takes over what the program wants, except for a new address, which gets a new page.
    /// Returns false when the page has to be closed.
    fn follow(&mut self) -> Result<bool> {
        let wanted = self.shared.wanted.lock().clone();
        if wanted.closed {
            return Ok(false);
        }
        let old = std::mem::replace(&mut self.settings, wanted.settings);
        let Size { width, height } = self.settings.size;
        let mut changed = old.css != self.settings.css;
        // SAFETY: valid interfaces of this thread.
        unsafe {
            if old.size != self.settings.size {
                changed = true;
                self.visual.SetSize(Vector2 {
                    X: width as f32,
                    Y: height as f32,
                })?;
                self.controller.SetBounds(RECT {
                    left: 0,
                    top: 0,
                    right: width as i32,
                    bottom: height as i32,
                })?;
            }
            if (self.visible, self.shows) != (wanted.visible, wanted.shows) {
                changed = true;
                (self.visible, self.shows) = (wanted.visible, wanted.shows);
                // Pages that are not visible stop their animations.
                self.controller.SetIsVisible(self.visible)?;
            }
        }
        if !self.visible {
            // Its next picture would be empty.
            self.shared.shown.lock().capture = None;
        }
        if changed {
            self.draw()?;
        }
        Ok(true)
    }

    fn load(&mut self) -> Result<()> {
        self.cancel(Timer::Slow);
        self.cancel(Timer::Retry);
        // Everything from before does not count any more.
        (self.navigation, self.loaded) = (None, false);
        let address = HSTRING::from(self.settings.url.trim());
        // SAFETY: valid interface of this thread.
        match unsafe { self.view.Navigate(&address) } {
            Err(e) if e.code() == E_INVALIDARG => {
                // It would not get better by itself.
                self.show_problem("The address of the page is not valid.".into());
                Ok(())
            }
            result => Ok(result?),
        }
    }

    fn handle(&mut self, event: Event) -> Result<()> {
        match event {
            Event::Started(id) => {
                self.by_page = self.loaded;
                self.navigation = Some(id);
                (self.document, self.late, self.loaded) = (false, false, false);
                self.cancel(Timer::Retry);
                self.start(Timer::Slow, SLOW);
                // A page that is tried again keeps its problem until it works.
                if self.problem.is_none() {
                    self.show(InputStatus::Starting);
                }
            }
            Event::Document(id) if self.navigation == Some(id) => {
                self.document = true;
                if self.late {
                    self.complete()?;
                }
            }
            Event::Finished {
                id,
                problem,
                stopped,
            } if self.navigation == Some(id) => match problem {
                Some(problem) if !(stopped && self.document) => self.fail(problem),
                _ => self.complete()?,
            },
            // Without a problem, the file came while the page went on.
            Event::File if self.problem.is_some() && self.by_page => self.complete()?,
            Event::File if self.problem.is_some() => {
                self.cancel(Timer::Retry);
                self.show_problem("The address leads to a file and not to a page.".into());
            }
            Event::Drawn(number) if number == self.draws => self.capture()?,
            Event::Ended(kind) => match kind {
                COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => {
                    return Err(Error::new(
                        ErrorKind::Backend,
                        "The browser for web pages ended unexpectedly. It starts again.",
                    ));
                }
                COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE => {
                    return Err(Error::new(
                        ErrorKind::Timeout,
                        "The page did not respond any more. It is loaded again.",
                    ));
                }
                COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                | COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED => {
                    self.fail("The page crashed. It is loaded again.".into());
                }
                // The browser starts its helpers again by itself.
                other => tracing::info!(kind = other.0, "a helper of the browser ended"),
            },
            // From navigations that do not count any more.
            _ => {}
        }
        Ok(())
    }

    fn elapsed(&mut self, id: usize) -> Result<()> {
        if id == Timer::Slow as usize {
            self.cancel(Timer::Slow);
            self.late = true;
            if self.document {
                self.complete()?;
            } else if self.problem.is_none() {
                self.show(InputStatus::Waiting {
                    reason: "The page is still loading.".into(),
                });
            }
        } else if id == Timer::Draw as usize {
            self.capture()?;
        } else if id == Timer::Retry as usize {
            self.load()?;
        }
        Ok(())
    }

    /// The page can be shown.
    fn complete(&mut self) -> Result<()> {
        self.cancel(Timer::Slow);
        self.cancel(Timer::Retry);
        if self.loaded {
            return Ok(());
        }
        self.loaded = true;
        self.loaded_at = Some(Instant::now());
        if self.problem.take().is_some() {
            tracing::info!(
                host = rules::host(&self.settings.url),
                "page is available again"
            );
        }
        self.draw()
    }

    fn fail(&mut self, reason: String) {
        self.cancel(Timer::Slow);
        self.loaded = false;
        let stable = |at: Instant| at.elapsed() > STABLE;
        if self.loaded_at.take().is_some_and(stable) {
            self.failures = 0;
        }
        self.failures += 1;
        self.start(Timer::Retry, rules::pause(self.failures));
        self.show_problem(reason);
    }

    fn show_problem(&mut self, reason: String) {
        if self.problem.as_ref() != Some(&reason) {
            tracing::info!(
                host = rules::host(&self.settings.url),
                reason,
                "page is not available"
            );
            self.problem = Some(reason.clone());
        }
        self.show(InputStatus::Failed { reason });
    }

    fn show(&self, status: InputStatus) {
        self.shared.shown.lock().status = status;
    }

    /// Asks the page to draw itself with the styles of the user. Until it has done that, the
    /// picture before stays.
    fn draw(&mut self) -> Result<()> {
        if !self.loaded || !self.visible {
            return Ok(());
        }
        self.draws += 1;
        self.start(Timer::Draw, DRAW);
        let (events, view, number) = (self.events.clone(), self.view.clone(), self.draws);
        let styles = rules::styles_request(&self.settings.css);
        call(&self.view, w!("Runtime.evaluate"), &styles, move || {
            let drawn = move || _ = events.send(Event::Drawn(number));
            // The answer comes after the page has reached the screen with these styles. Only
            // that matters here, nobody looks at the picture.
            _ = call(
                &view,
                w!("Page.captureScreenshot"),
                rules::SMALL_PICTURE,
                drawn,
            );
        })?;
        Ok(())
    }

    /// Starts a new capture, which always begins with the complete picture. An old one would
    /// keep its size and may still have pictures from before.
    fn capture(&mut self) -> Result<()> {
        self.cancel(Timer::Draw);
        // An answer that comes later does not count.
        self.draws += 1;
        if self.loaded && self.visible {
            let item = GraphicsCaptureItem::CreateFromVisual(&self.visual)?;
            let capture = GraphicsCapture::visual(self.gpu, item)?;
            let mut shown = self.shared.shown.lock();
            shown.capture = Some(capture);
            shown.status = InputStatus::Live;
        }
        Ok(())
    }

    fn start(&self, timer: Timer, time: Duration) {
        // SAFETY: a window of this thread. A timer that runs already starts again.
        unsafe {
            SetTimer(
                Some(self.window),
                timer as usize,
                time.as_millis() as u32,
                None,
            )
        };
    }

    fn cancel(&self, timer: Timer) {
        // SAFETY: a window of this thread. Fails if the timer does not run.
        let _ = unsafe { KillTimer(Some(self.window), timer as usize) };
    }
}

/// Calls a method of the browser, and `done` when it has ended or failed.
fn call(
    view: &ICoreWebView2,
    method: PCWSTR,
    parameters: &str,
    done: impl FnOnce() + 'static,
) -> windows::core::Result<()> {
    let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |_, _| {
        done();
        Ok(())
    }));
    // SAFETY: valid interface, used on the thread that it belongs to.
    unsafe { view.CallDevToolsProtocolMethod(method, &HSTRING::from(parameters), &done) }
}

/// The arguments of an event. They are never missing.
fn given<T>(args: Option<T>) -> windows::core::Result<T> {
    args.ok_or_else(|| E_POINTER.into())
}

fn open_environment(data: &Path, shared: &Shared) -> Result<ICoreWebView2Environment3> {
    let options = CoreWebView2EnvironmentOptions::default();
    let (tx, rx) = channel();
    let opened = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |result, environment| {
            let _ = tx.send(result.and_then(|()| given(environment)));
            Ok(())
        },
    ));
    // SAFETY: the options are complete before they are shared, and the texts live long enough.
    unsafe {
        options.set_additional_browser_arguments(ARGUMENTS.into());
        // Reports about crashes stay in the data folder and are not sent.
        options.set_is_custom_crash_reporting_enabled(true);
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &HSTRING::from(data),
            &ICoreWebView2EnvironmentOptions::from(options),
            &opened,
        )?;
    }
    Ok(wait(&rx, shared)?.cast()?)
}

fn open_controller(
    environment: &ICoreWebView2Environment3,
    window: HWND,
    shared: &Shared,
) -> Result<ICoreWebView2CompositionController> {
    let (tx, rx) = channel();
    let opened = CreateCoreWebView2CompositionControllerCompletedHandler::create(Box::new(
        move |result, controller| {
            let _ = tx.send(result.and_then(|()| given(controller)));
            Ok(())
        },
    ));
    // SAFETY: valid interface and window of this thread.
    unsafe { environment.CreateCoreWebView2CompositionController(window, &opened) }?;
    wait(&rx, shared)
}

/// Pages come from strangers. They can draw, run scripts and use the network like in every
/// browser. They cannot reach this program, open windows, ask the user something, save files
/// or start other programs.
fn restrict(view: &ICoreWebView2) -> windows::core::Result<()> {
    let token = &mut 0;
    // SAFETY: valid interfaces of this thread. The callbacks only use their arguments.
    unsafe {
        let settings: ICoreWebView2Settings8 = view.Settings()?.cast()?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetAreDevToolsEnabled(false)?;
        settings.SetAreDefaultContextMenusEnabled(false)?;
        settings.SetAreBrowserAcceleratorKeysEnabled(false)?;
        settings.SetIsStatusBarEnabled(false)?;
        settings.SetIsPasswordAutosaveEnabled(false)?;
        settings.SetIsGeneralAutofillEnabled(false)?;
        // Errors are shown by the program and not in the recording.
        settings.SetIsBuiltInErrorPageEnabled(false)?;
        // Addresses of overlays can contain keys, so they are not sent to be checked.
        settings.SetIsReputationCheckingRequired(false)?;
        settings.SetAreDefaultScriptDialogsEnabled(false)?;

        let view: ICoreWebView2_18 = view.cast()?;
        view.SetIsMuted(true)?;
        view.add_ScriptDialogOpening(
            &ScriptDialogOpeningEventHandler::create(Box::new(|_, args| {
                let args = given(args)?;
                let mut kind = Default::default();
                args.Kind(&mut kind)?;
                // "Do you want to leave this page?" All others are answered with "Cancel".
                if kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_BEFOREUNLOAD {
                    args.Accept()?;
                }
                Ok(())
            })),
            token,
        )?;
        view.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(|_, args| {
                let args: ICoreWebView2PermissionRequestedEventArgs3 = given(args)?.cast()?;
                args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
                args.SetSavesInProfile(false)?;
                args.SetHandled(true)
            })),
            token,
        )?;
        // Handled without a new web view means that there is no window.
        view.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
                given(args)?.SetHandled(true)
            })),
            token,
        )?;
        view.add_LaunchingExternalUriScheme(
            &LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, args| {
                given(args)?.SetCancel(true)
            })),
            token,
        )?;
        view.add_BasicAuthenticationRequested(
            &BasicAuthenticationRequestedEventHandler::create(Box::new(|_, args| {
                given(args)?.SetCancel(true)
            })),
            token,
        )?;
        view.add_ClientCertificateRequested(
            &ClientCertificateRequestedEventHandler::create(Box::new(|_, args| {
                let args = given(args)?;
                args.SetCancel(true)?;
                args.SetHandled(true)
            })),
            token,
        )?;
        view.add_ServerCertificateErrorDetected(
            &ServerCertificateErrorDetectedEventHandler::create(Box::new(|_, args| {
                given(args)?.SetAction(COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_CANCEL)
            })),
            token,
        )?;
        // Older versions do not have this event. They still ask for a click, which no page gets.
        if let Ok(view) = view.cast::<ICoreWebView2_27>() {
            view.add_ScreenCaptureStarting(
                &ScreenCaptureStartingEventHandler::create(Box::new(|_, args| {
                    let args = given(args)?;
                    args.SetCancel(true)?;
                    args.SetHandled(true)
                })),
                token,
            )?;
        }
    }
    Ok(())
}
