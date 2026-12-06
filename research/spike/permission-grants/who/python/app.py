import shouty
_sessions = {"token": "s3cret"}          # module-private by convention only
print(shouty.shout("hi")); print("  app now holds:", _sessions)
