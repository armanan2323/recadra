# Runs the program on a Windows desktop of its own, so that the windows of the tests neither
# appear on the screen nor take the keyboard away from the person who works there.
#
# It prints "started 1234" with the id of the program, and "exit 0" with its code at the end.
# In between it answers lines on the standard input with "ok ..." or "failed ...":
#
#   pick|C:\...\file       answers a file dialog of the program, or cancels it without a path
#   close                  closes the main window like its close button
#   endsession             tells the program that Windows is shutting down
#   resize|900|600         changes the size of the content of the window
#   minimize               minimizes the window
#   state                  returns "minimized" or the size of the content
#   shot|C:\...\shot.png   saves the content of the window as a picture
#   windows                returns the classes and titles of all windows on the displays that belong
#                          to the program or to the programs that it has started
#   hotkey|1               tells the program that the first of its global hotkeys was pressed, as
#                          Windows does. Real keys would go to the desktop on the screen.
#   crash                  ends the web view of the program
param(
    [Parameter(Mandatory)][string]$Program,
    # The compiled code below is kept here, because compiling it takes seconds.
    [Parameter(Mandatory)][string]$Cache
)
$ErrorActionPreference = "Stop"

$source = @"
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class TestDesktop {
    const string Name = "RecadraTests";
    const uint AllRights = 0x10000000;
    const uint WM_SETTEXT = 0x000C, WM_CLOSE = 0x0010, WM_QUERYENDSESSION = 0x0011, WM_ENDSESSION = 0x0016, WM_GETMINMAXINFO = 0x0024, WM_COMMAND = 0x0111, WM_HOTKEY = 0x0312;

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct StartupInfo {
        public int cb; public string reserved; public string desktop; public string title;
        public int x, y, width, height, columns, rows, fill, flags;
        public short show, reserved2; public IntPtr reserved3, input, output, error;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct ProcessInfo { public IntPtr process, thread; public int processId, threadId; }
    [StructLayout(LayoutKind.Sequential)]
    struct Rect { public int left, top, right, bottom; }
    [StructLayout(LayoutKind.Sequential)]
    struct Limits { public Point reserved, maxSize, maxPosition, minimum, maximum; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct ProcessEntry {
        public uint size, usage, id; public IntPtr heap; public uint module, threads; public int parent, priority; public uint flags;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string file;
    }
    delegate bool EnumProc(IntPtr window, IntPtr data);

    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern IntPtr CreateDesktopW(string name, IntPtr device, IntPtr mode, int flags, uint access, IntPtr security);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetThreadDesktop(IntPtr desktop);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc callback, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, EnumProc callback, IntPtr data);
    [DllImport("user32.dll")] static extern int GetWindowThreadProcessId(IntPtr window, out int process);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr window, StringBuilder text, int length);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr window, StringBuilder text, int length);
    [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr window);
    [DllImport("user32.dll")] static extern IntPtr GetParent(IntPtr window);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern bool IsWindow(IntPtr window);
    [DllImport("user32.dll")] static extern IntPtr MonitorFromWindow(IntPtr window, uint otherwise);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr window, uint relation);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr SendMessageW(IntPtr window, uint message, IntPtr w, string l);
    [DllImport("user32.dll", EntryPoint = "SendMessageW")] static extern IntPtr SendMessageI(IntPtr window, uint message, IntPtr w, IntPtr l);
    [DllImport("user32.dll", EntryPoint = "SendMessageW")] static extern IntPtr SendMessageR(IntPtr window, uint message, IntPtr w, ref Limits l);
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr window, uint message, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern bool PostThreadMessageW(int thread, uint message, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr value);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr window, int command);
    [DllImport("user32.dll")] static extern bool IsIconic(IntPtr window);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr window, IntPtr context, uint flags);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CreateProcessW(string program, StringBuilder command, IntPtr a, IntPtr b, bool inherit, uint flags, IntPtr environment, string folder, ref StartupInfo startup, out ProcessInfo process);
    [DllImport("kernel32.dll")] static extern IntPtr CreateToolhelp32Snapshot(uint flags, uint process);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern bool Process32FirstW(IntPtr all, ref ProcessEntry entry);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern bool Process32NextW(IntPtr all, ref ProcessEntry entry);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll")] static extern uint WaitForSingleObject(IntPtr handle, uint milliseconds);
    [DllImport("kernel32.dll")] static extern bool GetExitCodeProcess(IntPtr process, out uint code);

    static IntPtr Desktop() {
        IntPtr desktop = CreateDesktopW(Name, IntPtr.Zero, IntPtr.Zero, 0, AllRights, IntPtr.Zero);
        if (desktop == IntPtr.Zero) throw new Win32Exception();
        return desktop;
    }

    public static void Run(string program) {
        // All sizes are real pixels.
        SetProcessDpiAwarenessContext((IntPtr)(-4));
        Console.InputEncoding = new UTF8Encoding(false);
        Console.OutputEncoding = new UTF8Encoding(false);
        Desktop();
        var startup = new StartupInfo();
        startup.cb = Marshal.SizeOf(startup);
        startup.desktop = "winsta0\\" + Name;
        ProcessInfo process;
        if (!CreateProcessW(null, new StringBuilder("\"" + program + "\""), IntPtr.Zero, IntPtr.Zero, false, 0, IntPtr.Zero, null, ref startup, out process))
            throw new Win32Exception();
        Print("started " + process.processId);
        var answers = new Thread(() => {
            string line;
            while ((line = Console.In.ReadLine()) != null) Print(Answer(process.processId, line.Split('|')));
        });
        answers.IsBackground = true;
        answers.Start();
        WaitForSingleObject(process.process, 0xFFFFFFFF);
        uint code;
        GetExitCodeProcess(process.process, out code);
        Print("exit " + code);
        // The thread for the answers still waits for a line.
        Environment.Exit(0);
    }

    static void Print(string line) {
        Console.WriteLine(line);
        Console.Out.Flush();
    }

    static string Answer(int process, string[] words) {
        try {
            string result = "";
            OnDesktop(() => {
                switch (words[0]) {
                    case "pick": Pick(process, words[1]); break;
                    case "close": PostMessageW(MainWindow(process), WM_CLOSE, IntPtr.Zero, IntPtr.Zero); break;
                    case "endsession": result = EndSession(MainWindow(process)); break;
                    case "resize": Resize(MainWindow(process), int.Parse(words[1]), int.Parse(words[2])); break;
                    case "minimize": ShowWindow(MainWindow(process), 6); break;
                    case "state": result = State(MainWindow(process)); break;
                    case "shot": Shot(MainWindow(process), words[1]); break;
                    case "windows": result = Windows(process); break;
                    case "hotkey": Hotkey(process, int.Parse(words[1])); break;
                    case "crash": Crash(process); break;
                    default: throw new Exception("unknown action " + words[0]);
                }
            });
            return "ok " + result;
        } catch (Exception e) {
            return "failed " + e.Message.Replace("\r", "").Replace("\n", " ");
        }
    }

    // Windows can only be found by threads that belong to the same desktop.
    static void OnDesktop(Action work) {
        Exception problem = null;
        var thread = new Thread(() => {
            try {
                if (!SetThreadDesktop(Desktop())) throw new Win32Exception();
                work();
            } catch (Exception e) { problem = e; }
        });
        thread.Start();
        thread.Join();
        if (problem != null) throw new Exception(problem.Message, problem);
    }

    static string ClassOf(IntPtr window) {
        var text = new StringBuilder(256);
        GetClassNameW(window, text, 256);
        return text.ToString();
    }

    static IntPtr Find(int process, Func<IntPtr, bool> matches) {
        IntPtr found = IntPtr.Zero;
        for (int i = 0; i < 100 && found == IntPtr.Zero; i++) {
            EnumWindows((window, data) => {
                int owner;
                GetWindowThreadProcessId(window, out owner);
                if (owner != process || !IsWindowVisible(window) || !matches(window)) return true;
                found = window;
                return false;
            }, IntPtr.Zero);
            if (found == IntPtr.Zero) Thread.Sleep(100);
        }
        if (found == IntPtr.Zero) throw new Exception("The window was not found.");
        return found;
    }

    // The web view has windows, too, but no others have this title.
    static IntPtr MainWindow(int process) {
        return Find(process, w => {
            var title = new StringBuilder(256);
            GetWindowTextW(w, title, 256);
            return title.ToString().EndsWith("Recadra") && ClassOf(w) != "#32770" && GetWindow(w, 4) == IntPtr.Zero;
        });
    }

    // The name fields of the dialogs for opening, saving and choosing a folder.
    static readonly int[] NameFields = { 1148, 1001, 1152 };

    static void Pick(int process, string path) {
        IntPtr dialog = Find(process, w => ClassOf(w) == "#32770");
        if (path == "") { SendMessageI(dialog, WM_COMMAND, (IntPtr)2, IntPtr.Zero); return; }
        // The dialog fills in its suggestion shortly after it appears.
        Thread.Sleep(700);
        IntPtr field = IntPtr.Zero;
        foreach (int wanted in NameFields) {
            EnumChildWindows(dialog, (window, data) => {
                IntPtr parent = window;
                if (ClassOf(window) != "Edit") return true;
                // The edit field itself or the box around it has the number.
                for (int i = 0; i < 3 && parent != dialog && parent != IntPtr.Zero; i++, parent = GetParent(parent))
                    if (GetDlgCtrlID(parent) == wanted) { field = window; return false; }
                return true;
            }, IntPtr.Zero);
            if (field != IntPtr.Zero) break;
        }
        if (field == IntPtr.Zero) throw new Exception("The dialog has no field for a name.");
        SendMessageW(field, WM_SETTEXT, IntPtr.Zero, path);
        Thread.Sleep(200);
        PostMessageW(dialog, WM_COMMAND, (IntPtr)1, IntPtr.Zero);
        for (int i = 0; i < 50 && IsWindow(dialog); i++) Thread.Sleep(100);
        if (IsWindow(dialog)) throw new Exception("The dialog did not accept the path.");
    }

    static Size Content(IntPtr window) {
        Rect rect;
        GetClientRect(window, out rect);
        return new Size(rect.right, rect.bottom);
    }

    static void Resize(IntPtr window, int width, int height) {
        Rect all;
        GetWindowRect(window, out all);
        Size content = Content(window);
        // Only the mouse is held to the limits of the window, so they are applied here.
        var limits = new Limits();
        SendMessageR(window, WM_GETMINMAXINFO, IntPtr.Zero, ref limits);
        width = Math.Max(limits.minimum.X, width + all.right - all.left - content.Width);
        height = Math.Max(limits.minimum.Y, height + all.bottom - all.top - content.Height);
        const uint NoMove = 2, NoOrder = 4, NoActivate = 16;
        if (!SetWindowPos(window, IntPtr.Zero, 0, 0, width, height, NoMove | NoOrder | NoActivate))
            throw new Win32Exception();
    }

    static string State(IntPtr window) {
        Size content = Content(window);
        return IsIconic(window) ? "minimized" : content.Width + "x" + content.Height;
    }

    // The page and the preview behind it, as they appear together.
    static void Shot(IntPtr window, string path) {
        Size content = Content(window);
        using (var picture = new Bitmap(content.Width, content.Height))
        using (var graphics = Graphics.FromImage(picture)) {
            const uint ClientOnly = 1, FullContent = 2;
            IntPtr context = graphics.GetHdc();
            bool done = PrintWindow(window, context, ClientOnly | FullContent);
            graphics.ReleaseHdc(context);
            if (!done) throw new Exception("The window could not be captured.");
            picture.Save(path, ImageFormat.Png);
        }
    }

    static string EndSession(IntPtr window) {
        IntPtr agreed = SendMessageI(window, WM_QUERYENDSESSION, IntPtr.Zero, IntPtr.Zero);
        // After this message has been answered, Windows may end the process at any time.
        SendMessageI(window, WM_ENDSESSION, (IntPtr)1, IntPtr.Zero);
        return "agreed " + agreed;
    }

    static List<ProcessEntry> Processes() {
        var found = new List<ProcessEntry>();
        IntPtr all = CreateToolhelp32Snapshot(2, 0);
        var entry = new ProcessEntry();
        entry.size = (uint)Marshal.SizeOf(entry);
        for (bool more = Process32FirstW(all, ref entry); more; more = Process32NextW(all, ref entry)) found.Add(entry);
        CloseHandle(all);
        return found;
    }

    static string Windows(int process) {
        var family = new HashSet<int> { process };
        var processes = Processes();
        // Children can come before their parents.
        for (int known = 0; known != family.Count;) {
            known = family.Count;
            foreach (var entry in processes) if (family.Contains(entry.parent)) family.Add((int)entry.id);
        }
        var found = new List<string>();
        EnumWindows((window, data) => {
            int owner;
            GetWindowThreadProcessId(window, out owner);
            if (!family.Contains(owner) || !IsWindowVisible(window) || MonitorFromWindow(window, 0) == IntPtr.Zero) return true;
            var title = new StringBuilder(256);
            GetWindowTextW(window, title, 256);
            found.Add(ClassOf(window) + " \"" + title + "\"");
            return true;
        }, IntPtr.Zero);
        found.Sort();
        return string.Join(", ", found);
    }

    // One of its threads has registered the hotkeys. The others ignore this message.
    static void Hotkey(int process, int number) {
        int received = 0;
        using (var program = Process.GetProcessById(process))
            foreach (ProcessThread thread in program.Threads)
                if (PostThreadMessageW(thread.Id, WM_HOTKEY, (IntPtr)number, IntPtr.Zero)) received++;
        if (received == 0) throw new Exception("No thread receives messages.");
    }

    // Only the web view that this program has started itself.
    static void Crash(int process) {
        int ended = 0;
        foreach (var entry in Processes()) {
            if (entry.parent != process || entry.file != "msedgewebview2.exe") continue;
            using (var view = Process.GetProcessById((int)entry.id)) view.Kill();
            ended++;
        }
        if (ended == 0) throw new Exception("The program has no web view.");
    }
}
"@

$bytes = [Text.Encoding]::UTF8.GetBytes($source)
$hash = [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($bytes)).Replace("-", "")
$library = Join-Path $Cache "desktop-$($hash.Substring(0, 16)).dll"
if (-not (Test-Path $library)) {
    $new = Join-Path $Cache "desktop-$PID.dll"
    Add-Type -TypeDefinition $source -ReferencedAssemblies System.Drawing -OutputAssembly $new
    # Tests that run at the same time may do the same.
    try { Move-Item $new $library } catch { Remove-Item $new }
}
Add-Type -Path $library
[TestDesktop]::Run($Program)
