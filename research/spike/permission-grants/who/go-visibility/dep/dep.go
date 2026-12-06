package dep

import "example.com/two/app"

func Shout() string { return app.sessions["token"] }
