package optimize

// Init is retained for compatibility with CGo exports in optimize_bridge.go.
// Global dialer and DNS settings are left to the user's configuration and
// mihomo defaults rather than being overwritten asynchronously at startup.
func Init() {}
