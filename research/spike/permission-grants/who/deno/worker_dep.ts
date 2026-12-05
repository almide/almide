import { shout } from "./dep/fmt.ts";
self.onmessage = async (m) => { (self as any).postMessage(await shout(m.data)); };
