// A device with a passkey, in software, for docker/smoke-test.sh.
//
//   node passkey.mjs add <address> <setup code> <key file>   adds a passkey
//   node passkey.mjs sign-in <address> <key file>            prints a curl cookie file
import { createHash, generateKeyPairSync, randomBytes, sign } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';

const [action, address, ...rest] = process.argv.slice(2);
const sha256 = (data) => createHash('sha256').update(data).digest();

async function post(path, body) {
  const reply = await fetch(address + path, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', Origin: address },
    body: JSON.stringify(body),
  });
  if (!reply.ok) throw new Error(`${path}: ${reply.status} ${await reply.text()}`);
  return reply;
}

const clientData = (type, challenge) =>
  Buffer.from(JSON.stringify({ type, challenge, origin: address, crossOrigin: false }));

/** Which site it is for, that the owner was present and recognized, and a use counter of 0. */
const authenticatorData = (site, flags) => Buffer.concat([sha256(site), Buffer.from([0x05 | flags, 0, 0, 0, 0])]);

const credential = (id, response) => ({
  id,
  rawId: id,
  type: 'public-key',
  response: Object.fromEntries(Object.entries(response).map(([key, value]) => [key, value.toString('base64url')])),
});

async function add(code, file) {
  const { ceremony, options } = await (await post('/auth/setup/start', { code })).json();
  const { privateKey, publicKey } = generateKeyPairSync('ec', { namedCurve: 'P-256' });
  const { x, y } = publicKey.export({ format: 'jwk' });
  const id = randomBytes(16);
  const data = Buffer.concat([
    authenticatorData(options.publicKey.rp.id, 0x40),
    Buffer.alloc(16), // which model it is: not said
    Buffer.from([0, id.length]),
    id,
    // The public key in COSE form: {1: 2, 3: -7, -1: 1, -2: x, -3: y}
    Buffer.from('a5010203262001215820', 'hex'),
    Buffer.from(x, 'base64url'),
    Buffer.from('225820', 'hex'),
    Buffer.from(y, 'base64url'),
  ]);
  // {"fmt": "none", "attStmt": {}, "authData": data}
  const attestationObject = Buffer.concat([
    Buffer.from('\xa3\x63fmt\x64none\x67attStmt\xa0\x68authData\x58', 'latin1'),
    Buffer.from([data.length]),
    data,
  ]);
  const made = credential(id.toString('base64url'), {
    attestationObject,
    clientDataJSON: clientData('webauthn.create', options.publicKey.challenge),
  });
  await post('/auth/setup/finish', { code, ceremony, credential: made, name: 'Smoke test' });
  writeFileSync(file, JSON.stringify({ id: made.id, key: privateKey.export({ type: 'pkcs8', format: 'pem' }) }));
}

async function signIn(file) {
  const { id, key } = JSON.parse(readFileSync(file, 'utf8'));
  const { ceremony, options } = await (await post('/auth/passkey/start', {})).json();
  const authenticator = authenticatorData(options.publicKey.rpId, 0);
  const client = clientData('webauthn.get', options.publicKey.challenge);
  const signature = sign('sha256', Buffer.concat([authenticator, sha256(client)]), key);
  const answer = credential(id, { authenticatorData: authenticator, clientDataJSON: client, signature });
  const reply = await post('/auth/passkey/finish', { ceremony, credential: answer });
  const [name, value] = reply.headers.get('set-cookie').split(';')[0].split('=');
  console.log([new URL(address).hostname, 'FALSE', '/', 'FALSE', '0', name, value].join('\t'));
}

await (action === 'add' ? add(...rest) : signIn(...rest));
