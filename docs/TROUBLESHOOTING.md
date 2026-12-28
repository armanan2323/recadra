# Troubleshooting

Most problems are explained in the program: next to the source, in the Session tab or in
Settings > Encoders. Tools > Log shows details. Tools > Diagnostics report creates a text for
a bug report, without stream keys and without the name of your user folder.

## Picture

**A display stays black or shows an error.** Open the settings of the source and set "Method"
to "Windows Graphics Capture". The other method, Desktop Duplication, does not work on
notebooks when Windows assigns the display to another graphics card.

**A window delivers no picture.** Restore it if it is minimized. Windows of programs that run
as administrator may not be capturable. Protected content, such as some video services,
always stays black.

**A game is not found.** Set it to borderless or windowed fullscreen, or capture the display.

**The camera does not start.** Many cameras work with only one program at a time, so close the
others. Also check Windows Settings > Privacy & security > Camera, "Let desktop apps access
your camera".

**A web page does not appear.** The Source tab says what is wrong. If it says nothing, the page
may be empty until something happens, like most overlays for alerts. Many services have a
button that sends a test alert. If the page needs a click or a sign-in, it cannot be used as
a source.

**A web page has the wrong background.** The styles of the source hide the background color of
the page. Some pages have a picture or a box on top of it. Add
`background: transparent !important` for that element, or look for a transparent version of
the overlay in the settings of the service.

**Other programs show the Recadra window as black or not at all.** While a display is
captured, the window is hidden from captures to avoid an endless picture. Switch this off in
Settings > General.

## Sound

**The microphone is silent.** Check the mute button in the mixer, the device in the source,
and Windows Settings > Privacy & security > Microphone, "Let desktop apps access your
microphone".

**Desktop audio is silent.** The source records the device that is chosen in it. If you
listen through another one, choose that or the default device.

**Sound and picture do not match.** Cameras are often a little late. Delay the microphone with
the sync offset in its sound settings.

**I hear an echo.** Use headphones for monitoring, or switch the headphone button off.

## Recording and encoders

**No hardware encoder is offered.** Settings > Encoders says why for each one. Often the
graphics driver is too old. After an update, test the encoders again on that page.

**Frames are dropped or late.** Tools > Performance shows where. "Late" means that composing
the picture takes too long, "dropped" that an encoder, the disk or the network does. Late frames
are counted from the start of the program, dropped ones from the start of the recording or stream.
A few are normal, thousands are not. Try a lower frame rate first: 60 instead of 120 halves the
work, and most video services show no more than 60. An encoder of the graphics card, a faster
preset and a smaller output size help as well.

**A recorded game stutters, or it loses frames while it is recorded.** A game without a frame
limit fills the graphics card, and too little is left for the recording. Limit the frame rate
of the game to a value that it always reaches. With two graphics cards, leave Settings >
Advanced > Graphics card and the encoder on "Automatic". If that does not help, choose the
card that the game does not use. Tools > Performance shows which one is in use.

**A player shows no picture.** Older players know neither HEVC nor AV1. Choose H.264 in
Settings > Recording.

**The key for the replay does nothing.** The top of the window has to say "Replay on", because
the replay is off after every start. The key has to work "In all programs", and Settings >
Hotkeys says if another program has taken it. Two low notes mean that the key has arrived but
nothing was saved. The message in the window says why.

**A recording was interrupted.** Open File > Recordings and choose Repair. This creates a
complete copy next to the original, which stays unchanged.

**FFmpeg could not be loaded.** The folder `ffmpeg` next to the program is missing or
incomplete. Install Recadra again, or unpack the portable package completely.

## Streaming

**The server refuses the stream.** Enter the key again. Each service has a key of its own. Many
services accept only one stream per key, so end the stream in other programs first. YouTube can take up
to 24 hours before it allows the first stream, and Twitch wants two-factor authentication.

**The server cannot be reached.** Compare the address with the one of your service. If YouTube or
Twitch has a new one, choose "Other" in Settings > Streaming and enter it. Company and school
networks often block RTMP (port 1935). Try the address of your service that starts with `rtmps`,
which usually uses port 443.

**The certificate is not valid.** Check the date of your computer. Recadra does not
connect to servers with an invalid certificate.

**The stream breaks again and again.** Lower the bit rate, and use a cable instead of Wi-Fi.

**Frames are dropped since I stream to two services.** Your connection has to send twice as much.
Lower the bit rate, or switch the second server off. A speed test on the internet shows your
upload, which is often much lower than the download.

**Only one of two services gets the stream.** The Session tab shows the reason for each server.
"Connect now" tries it again without ending the other stream.

## The program

**Nothing happens when I start it.** It is already running, and its window should have come to
the front. If not, end `recadra.exe` in the Task Manager and look at the newest file in
the log folder (see the [user guide](USER_GUIDE.md#where-things-are)).

**It does not start any more.** Rename `settings.json` in the settings folder. Recadra then
starts with standard settings and keeps scenes and profiles.

**I want to start from the beginning.** Close Recadra and rename the settings folder. If you have
used Rift Studio, rename `%APPDATA%\dev.riftstudio.desktop` as well, because Recadra would copy
everything from there again.
