// Fetches the page's own files with real progress (bytes received).

/** `files` = [{ url, size }]; `size` is the built size, for a total. */
export async function fetchAll(files, onProgress) {
  const total = files.reduce((sum, file) => sum + file.size, 0);
  let done = 0;
  onProgress(0, total);
  return Promise.all(
    files.map(async ({ url }) => {
      const response = await fetch(url);
      if (!response.ok) throw new Error(`${url}: ${response.status}`);
      if (!response.body) {
        const whole = await response.arrayBuffer();
        done += whole.byteLength;
        onProgress(done, total);
        return whole;
      }
      const chunks = [];
      let length = 0;
      const reader = response.body.getReader();
      for (;;) {
        const { done: end, value } = await reader.read();
        if (end) break;
        chunks.push(value);
        length += value.length;
        done += value.length;
        onProgress(done, total);
      }
      const whole = new Uint8Array(length);
      let at = 0;
      for (const chunk of chunks) {
        whole.set(chunk, at);
        at += chunk.length;
      }
      return whole.buffer;
    }),
  );
}
