// SPDX-License-Identifier: MIT
// Works with WebAssembly.Module in a browser worker or in Node.js.
export function createBadgeRenderer(module) {
  const { exports: guest } = new WebAssembly.Instance(module, {});
  const encoder = new TextEncoder();
  return (name) => {
    if (typeof name !== 'string' || !name.length || name.length > 96) {
      throw new TypeError('Expected a short name.');
    }
    const bytes = encoder.encode(name);
    const ptr = guest.reserve_name(bytes.length);
    if (!ptr) throw new RangeError('Name is too long.');
    new Uint8Array(guest.memory.buffer, ptr, bytes.length).set(bytes);
    const length = guest.render_badge();
    // Rendering can grow memory. Get a fresh view and copy the result.
    const result = new Uint8Array(guest.memory.buffer, guest.result_ptr(), Math.abs(length));
    if (length <= 0) throw new Error(new TextDecoder().decode(result));
    return result.slice();
  };
}
