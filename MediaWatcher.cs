using System;
using Windows.Media.Control;

namespace OledGuard
{
    /// <summary>
    /// Asks Windows' media controls (the same list behind the volume flyout) whether anything is playing.
    /// Browsers (YouTube, Netflix…), the Media Player app, VLC, Spotify and most players report here.
    /// </summary>
    internal sealed class MediaWatcher
    {
        GlobalSystemMediaTransportControlsSessionManager? _manager;

        public async void Start()
        {
            try { _manager = await GlobalSystemMediaTransportControlsSessionManager.RequestAsync(); }
            catch { _manager = null; }   // media controls unavailable: detection is simply off
        }

        public bool IsPlaying()
        {
            if (_manager == null) return false;
            try
            {
                foreach (var session in _manager.GetSessions())
                {
                    if (session.GetPlaybackInfo()?.PlaybackStatus == GlobalSystemMediaTransportControlsSessionPlaybackStatus.Playing)
                        return true;
                }
            }
            catch { }
            return false;
        }
    }
}
