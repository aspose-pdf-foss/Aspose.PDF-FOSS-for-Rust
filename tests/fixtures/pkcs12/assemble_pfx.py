"""Assemble a PKCS#12 file by hand (RFC 7292) — for orderings and
layouts the openssl CLI will not produce. Certificates go into a plain
(id-data) SafeContents in the order given; the key bag is an
EncryptedPrivateKeyInfo made elsewhere; MAC is HMAC-SHA256 keyed by the
RFC 7292 Appendix B.2 KDF (ID=3) over the BMPString password.

usage: assemble_pfx.py out.p12 password epki.der cert1.der [cert2.der ...]
"""
import hashlib, hmac, os, sys

def tlv(tag, body):
    n = len(body)
    if n < 0x80: l = bytes([n])
    else:
        b = n.to_bytes((n.bit_length() + 7) // 8, 'big'); l = bytes([0x80 | len(b)]) + b
    return bytes([tag]) + l + body
seq = lambda *xs: tlv(0x30, b''.join(xs))
octet = lambda b: tlv(0x04, b)
def oid(dotted):
    p = [int(x) for x in dotted.split('.')]; out = bytes([40 * p[0] + p[1]])
    for v in p[2:]:
        enc = [v & 0x7f]; v >>= 7
        while v: enc.append(0x80 | (v & 0x7f)); v >>= 7
        out += bytes(reversed(enc))
    return tlv(0x06, out)
integer = lambda v: tlv(0x02, v.to_bytes((v.bit_length() + 8) // 8, 'big'))
explicit0 = lambda b: tlv(0xA0, b)

DATA = '1.2.840.113549.1.7.1'
def content_info_data(payload): return seq(oid(DATA), explicit0(octet(payload)))

def p12_kdf(password, salt, iters, idbyte, n, hname='sha256'):
    h = hashlib.new(hname); u, v = h.digest_size, h.block_size
    pw = (password.encode('utf-16-be') + b'\0\0') if password is not None else b''
    D = bytes([idbyte]) * v
    fill = lambda s: (s * ((v * ((len(s) + v - 1) // v)) // len(s) + 1))[: v * ((len(s) + v - 1) // v)] if s else b''
    I = bytearray(fill(salt) + fill(pw)); out = b''
    while len(out) < n:
        A = D + bytes(I)
        for _ in range(iters): A = hashlib.new(hname, A).digest()
        out += A
        B = int.from_bytes((A * (v // u + 1))[:v], 'big')
        for j in range(0, len(I), v):
            x = (int.from_bytes(I[j:j + v], 'big') + B + 1) % (1 << (8 * v))
            I[j:j + v] = x.to_bytes(v, 'big')
    return out[:n]

out, pw, epki, *certs = sys.argv[1:]
cert_bags = [seq(oid('1.2.840.113549.1.12.10.1.3'),
                 explicit0(seq(oid('1.2.840.113549.1.9.22.1'), explicit0(octet(open(c, 'rb').read()))))) for c in certs]
key_bag = seq(oid('1.2.840.113549.1.12.10.1.2'), explicit0(open(epki, 'rb').read()))
auth_safe = seq(content_info_data(seq(*cert_bags)), content_info_data(seq(key_bag)))
salt, iters = os.urandom(8), 2048
mac_key = p12_kdf(pw, salt, iters, 3, 32)
mac = hmac.new(mac_key, auth_safe, hashlib.sha256).digest()
mac_data = seq(seq(seq(oid('2.16.840.1.101.3.4.2.1'), tlv(0x05, b'')), octet(mac)), octet(salt), integer(iters))
open(out, 'wb').write(seq(integer(3), content_info_data(auth_safe), mac_data))
