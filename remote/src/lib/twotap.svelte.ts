// Confirmation by tapping twice: the first tap arms the action (the button
// says "tap again"), a second tap within 4 s runs it. Used instead of
// window.confirm(), which WKWebView (the iOS app) silently answers with false.
export function twoTap(ms = 4000) {
  let armed = $state<string | null>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;
  return {
    get armed() {
      return armed;
    },
    tap(key: string, act: () => void) {
      clearTimeout(timer);
      if (armed === key) {
        armed = null;
        act();
        return;
      }
      armed = key;
      timer = setTimeout(() => (armed = null), ms);
    },
    reset() {
      clearTimeout(timer);
      armed = null;
    },
  };
}
