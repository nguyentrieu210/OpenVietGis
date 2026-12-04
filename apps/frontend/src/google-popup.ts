export async function googleInPopup(
  start: (popup: Window, channelName: string) => Promise<void>,
  signal: AbortSignal
) {
  const channelName = `openvietgis-google-${crypto.randomUUID()}`;
  const channel = new BroadcastChannel(channelName);
  const popup = window.open("about:blank", "_blank", "popup,width=480,height=680");
  if (!popup) {
    channel.close();
    throw new Error("popup_blocked");
  }
  popup.opener = null;
  popup.document.title = "OpenVietGIS";

  let timeout = 0;
  let abort = () => {};
  try {
    const result = new Promise<void>((resolve, reject) => {
      abort = () => reject(new DOMException("Cancelled", "AbortError"));
      signal.addEventListener("abort", abort, {once: true});
      timeout = window.setTimeout(() => reject(new Error("google_expired")), 300000);
      channel.onmessage = ({data}) => {
        if (data === "success") resolve();
        else if (typeof data === "string") reject(new Error(data));
      };
    });
    await Promise.all([result, start(popup, channelName)]);
  } finally {
    clearTimeout(timeout);
    signal.removeEventListener("abort", abort);
    channel.close();
    popup.close();
  }
}

export function finishGooglePopup(channelName: string, status: string) {
  const channel = new BroadcastChannel(channelName);
  channel.postMessage(status);
  channel.close();
  window.close();
}
