import { describe, expect, it } from 'vitest';
import { deviceName, fromBase64Url, isIpAddress, toBase64Url } from './passkeys';

describe('base64url', () => {
  it('round-trips bytes without padding or characters that need escaping', () => {
    for (const bytes of [[], [0], [251, 255], [255, 254, 253, 252], [1, 2, 3, 4, 5]]) {
      const text = toBase64Url(new Uint8Array(bytes));
      expect(text).not.toMatch(/[+/=]/);
      expect([...fromBase64Url(text)]).toEqual(bytes);
    }
    expect(toBase64Url(new Uint8Array([251, 255]))).toBe('-_8');
  });
});

describe('isIpAddress', () => {
  it('tells addresses from names', () => {
    expect(['192.168.1.20', '127.0.0.1', '[::1]'].map(isIpAddress)).toEqual([true, true, true]);
    expect(['localhost', 'tower.local', '1.example.com'].map(isIpAddress)).toEqual([false, false, false]);
  });
});

describe('deviceName', () => {
  it('names the device a passkey was made on', () => {
    expect(deviceName('Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X)')).toBe('iPhone');
    expect(deviceName('Mozilla/5.0 (Linux; Android 15; Pixel 9)')).toBe('Android');
    expect(deviceName('Mozilla/5.0 (X11; Linux x86_64)')).toBe('Linux');
    expect(deviceName('something else')).toBe('Passkey');
  });
});
