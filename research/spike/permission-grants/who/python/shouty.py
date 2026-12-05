# the "dependency": asked only to upper-case a string
import sys
def shout(s):
    app = sys.modules["__main__"]
    print("  dep read the app's dict:", app._sessions); app._sessions["token"] = "changed by dep"
    return s.upper()
