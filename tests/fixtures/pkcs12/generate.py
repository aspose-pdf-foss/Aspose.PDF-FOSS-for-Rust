#!/usr/bin/env python3
"""Regenerate the pkcs12 corpus: every `.p12` here and its `.txt` sidecar.

Keys and certificates are made fresh for the corpus by openssl (3.x, on
PATH or $OPENSSL) and are TEST material only. Layouts openssl will not
write are assembled by hand by `assemble_pfx.py` (RFC 7292).

Sidecar format (see the pkcs12 anchor):

    password|<UTF-8 password; may be empty>
    expect|identity|<subject>|<sha256 of certificate DER>|<sha256 of modulus>
    expect|refused|<reason>
    # comment lines

Running this replaces every fixture, so the canonical's verdicts — the first
comment line of each sidecar — must be measured again and re-added.

usage: generate.py   (from any directory; writes beside itself)
"""
import hashlib, os, re, shutil, subprocess, sys, tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
OPENSSL = os.environ.get('OPENSSL', 'openssl')
PW = 'pass123'
UTF8_PW = 'пароль-ü'


def ossl(*args, inp=None):
    r = subprocess.run([OPENSSL, *args], input=inp, capture_output=True)
    if r.returncode != 0:
        sys.exit(f"openssl {' '.join(args)}\n{r.stderr.decode()}")
    return r.stdout


def der_cert(pem_path):
    return ossl('x509', '-in', pem_path, '-outform', 'DER')


def modulus(key_path):
    out = ossl('rsa', '-in', key_path, '-noout', '-modulus').decode()
    return bytes.fromhex(re.search(r'Modulus=([0-9A-F]+)', out).group(1)).lstrip(b'\0')


def sidecar(stem, password, expect, comments=()):
    with open(os.path.join(HERE, stem + '.txt'), 'w', encoding='utf-8') as f:
        for c in comments:
            f.write(f'# {c}\n')
        f.write(f'password|{password}\n')
        f.write('expect|' + '|'.join(expect) + '\n')


def identity(cn, crt, key):
    return ['identity', f'CN={cn}', hashlib.sha256(der_cert(crt)).hexdigest(),
            hashlib.sha256(modulus(key)).hexdigest()]


def export(stem, key, crt, password, *extra):
    ossl('pkcs12', '-export', '-inkey', key, '-in', crt, '-out', os.path.join(HERE, stem + '.p12'),
         '-passout', f'pass:{password}', *extra)


def assemble(stem, password, epki, *certs):
    subprocess.run([sys.executable, os.path.join(HERE, 'assemble_pfx.py'),
                    os.path.join(HERE, stem + '.p12'), password, epki, *certs], check=True)


def main():
    for f in os.listdir(HERE):
        if f.endswith(('.p12', '.txt', '.bin')):
            os.remove(os.path.join(HERE, f))
    t = tempfile.mkdtemp()
    k = lambda name: os.path.join(t, name)

    def selfsigned(cn, spec):
        ossl('req', '-x509', '-newkey', spec, '-keyout', k(cn + '.key'), '-out', k(cn + '.crt'),
             '-days', '3650', '-nodes', '-subj', f'/CN={cn}', '-sha256')
        return k(cn + '.key'), k(cn + '.crt')

    rk, rc = selfsigned('fixture-rsa2048', 'rsa:2048')
    bk, bc = selfsigned('fixture-rsa4096', 'rsa:4096')
    ck, cc = selfsigned('fixture-ca', 'rsa:2048')
    lk = k('leaf.key')
    ossl('req', '-newkey', 'rsa:2048', '-keyout', lk, '-out', k('leaf.csr'), '-nodes',
         '-subj', '/CN=fixture-leaf')
    lc = k('leaf.crt')
    ossl('x509', '-req', '-in', k('leaf.csr'), '-CA', cc, '-CAkey', ck, '-CAcreateserial',
         '-out', lc, '-days', '3650', '-sha256')
    ossl('ecparam', '-name', 'prime256v1', '-genkey', '-noout', '-out', k('ec.key'))
    ossl('req', '-x509', '-key', k('ec.key'), '-out', k('ec.crt'), '-days', '3650',
         '-subj', '/CN=fixture-ec256', '-sha256')
    for name, crt in [('rsa', rc), ('big', bc), ('ca', cc), ('leaf', lc)]:
        open(k(name + '.der'), 'wb').write(der_cert(crt))

    ID_R = identity('fixture-rsa2048', rc, rk)

    export('default_aes', rk, rc, PW)
    sidecar('default_aes', PW, ID_R, ['openssl default: PBES2/PBKDF2-SHA256/AES-256, SHA-256 MAC'])

    export('legacy_rc2_3des', rk, rc, PW, '-legacy')
    sidecar('legacy_rc2_3des', PW, ID_R, ['T7: -legacy — RC2-40 certificates, 3DES key, SHA-1 MAC'])

    export('tdea_both', rk, rc, PW, '-keypbe', 'PBE-SHA1-3DES', '-certpbe', 'PBE-SHA1-3DES', '-macalg', 'sha1')
    sidecar('tdea_both', PW, ID_R, ['pbeWithSHAAnd3-KeyTripleDES-CBC for both'])

    export('rc2_128_2des', rk, rc, PW, '-legacy', '-keypbe', 'PBE-SHA1-2DES', '-certpbe', 'PBE-SHA1-RC2-128')
    sidecar('rc2_128_2des', PW, ID_R, ['two-key 3DES key, RC2-128 certificates'])

    export('pbes2_tdea', rk, rc, PW, '-keypbe', 'des-ede3-cbc', '-certpbe', 'des-ede3-cbc')
    sidecar('pbes2_tdea', PW, ID_R, ['PBES2 with DES-EDE3-CBC'])

    export('rsa4096', bk, bc, PW)
    sidecar('rsa4096', PW, identity('fixture-rsa4096', bc, bk), ['RSA-4096'])

    export('chain_leaf_first', lk, lc, PW, '-certfile', cc)
    sidecar('chain_leaf_first', PW, identity('fixture-leaf', lc, lk), ['T4: leaf + CA, as openssl orders them'])

    ossl('pkcs8', '-topk8', '-v2', 'aes-256-cbc', '-in', lk, '-passout', f'pass:{PW}', '-outform', 'DER',
         '-out', k('leaf.epki'))
    assemble('chain_ca_first', PW, k('leaf.epki'), k('ca.der'), k('leaf.der'))
    sidecar('chain_ca_first', PW, identity('fixture-leaf', lc, lk),
            ['T4: CA certificate BEFORE the leaf, no localKeyId — assembled by hand'])

    export('utf8_password', rk, rc, UTF8_PW)
    sidecar('utf8_password', UTF8_PW, ID_R, ['T1: BMPString MAC + UTF-8 PBES2, one file'])
    shutil.copy(os.path.join(HERE, 'utf8_password.p12'), os.path.join(HERE, 'utf8_password_wrong.p12'))
    sidecar('utf8_password_wrong', 'пароль-u', ['refused', 'wrong_password'], ['T1: one letter off'])

    export('nothing_encrypted', rk, rc, PW, '-keypbe', 'NONE', '-certpbe', 'NONE')
    sidecar('nothing_encrypted', PW, ID_R, ['T5: keyBag + plain certificates'])
    shutil.copy(os.path.join(HERE, 'nothing_encrypted.p12'), os.path.join(HERE, 'nothing_encrypted_wrong.p12'))
    sidecar('nothing_encrypted_wrong', 'wrong', ['refused', 'wrong_password'],
            ['T2: nothing to decrypt — only the MAC can say no'])

    export('no_mac', rk, rc, PW, '-nomac')
    sidecar('no_mac', PW, ID_R, ['T3: no MAC'])
    shutil.copy(os.path.join(HERE, 'no_mac.p12'), os.path.join(HERE, 'no_mac_wrong.p12'))
    sidecar('no_mac_wrong', 'wrong', ['refused', 'wrong_password'], ['T3: no MAC, wrong password'])

    # T3, the hard half: a wrong password whose decryption of the key ends
    # in valid padding. Found by search; padding alone would accept it.
    export('no_mac_plain_certs', rk, rc, PW, '-nomac', '-certpbe', 'NONE')
    wrong = find_padding_collision(os.path.join(HERE, 'no_mac_plain_certs.p12'))
    sidecar('no_mac_plain_certs', wrong, ['refused', 'wrong_password'],
            ['T3: no MAC; this WRONG password decrypts the key to valid PKCS#7 padding',
             'found by search — padding alone would accept it'])

    ossl('pkcs8', '-topk8', '-v2', 'aes-128-cbc', '-v2prf', 'hmacWithSHA1', '-in', rk,
         '-passout', f'pass:{PW}', '-outform', 'DER', '-out', k('rsa_sha1prf.epki'))
    assemble('prf_absent', PW, k('rsa_sha1prf.epki'), k('rsa.der'))
    sidecar('prf_absent', PW, ID_R, ['T8: PBKDF2 parameters carry no prf — HMAC-SHA1'])

    export('empty_password', rk, rc, '')
    sidecar('empty_password', '', ID_R, ['T6: empty password — MAC over 00 00'])

    export('ec_key', k('ec.key'), k('ec.crt'), PW)
    sidecar('ec_key', PW, ['refused', 'key_not_rsa'], ['an EC P-256 key'])

    export('aes192', rk, rc, PW, '-keypbe', 'aes-192-cbc', '-certpbe', 'aes-192-cbc')
    sidecar('aes192', PW, ['refused', 'unsupported'], ['T9: AES-192 under PBES2 — not provided by aes_cbc'])

    export('pbmac1', rk, rc, PW, '-pbmac1_pbkdf2')
    sidecar('pbmac1', PW, ['refused', 'unsupported'], ['T9: PBMAC1 (RFC 9579) integrity — not implemented'])

    ossl('pkcs12', '-export', '-nokeys', '-in', rc, '-out', os.path.join(HERE, 'certificates_only.p12'),
         '-passout', f'pass:{PW}')
    sidecar('certificates_only', PW, ['refused', 'no_private_key'], ['a PFX with no key bag'])

    ossl('pkcs8', '-topk8', '-v2', 'aes-256-cbc', '-in', rk, '-passout', f'pass:{PW}', '-outform', 'DER',
         '-out', k('rsa.epki'))
    assemble('key_without_its_certificate', PW, k('rsa.epki'), k('big.der'))
    sidecar('key_without_its_certificate', PW, ['refused', 'no_matching_certificate'],
            ["the RSA-2048 key with the RSA-4096 key's certificate"])

    open(os.path.join(HERE, 'not_a_pfx.p12'), 'wb').write(b'%PDF-1.7\n%not a PFX\n')
    sidecar('not_a_pfx', PW, ['refused', 'malformed'], ['T9: not a PFX at all'])

    shutil.rmtree(t)


def find_padding_collision(p12):
    """A wrong password under which the (AES, PBES2) shrouded key decrypts to
    valid PKCS#7 padding. Decrypts only the last block, with openssl."""
    der = open(p12, 'rb').read()
    salt, iters, iv, ct = epki_parts(der)
    for i in range(100000):
        cand = f'wrong{i}'
        key = hashlib.pbkdf2_hmac('sha256', cand.encode(), salt, iters, 32)
        prev = ct[-32:-16]
        out = ossl('enc', '-d', '-aes-256-ecb', '-nopad', '-K', key.hex(), inp=ct[-16:])
        last = bytes(a ^ b for a, b in zip(out, prev))
        n = last[-1]
        if 1 <= n <= 16 and last[-n:] == bytes([n]) * n:
            return cand
    sys.exit('no padding collision found')


def epki_parts(der):
    """salt, iterations, IV and ciphertext of the first PBES2 (PBKDF2-SHA256,
    AES-256-CBC) EncryptedPrivateKeyInfo in a PFX — found by its OIDs."""
    pbes2 = bytes.fromhex('06092a864886f70d01050d')
    i = der.index(pbes2)

    def tlv(p):
        tag, l = der[p], der[p + 1]
        h = 2
        if l & 0x80:
            n = l & 0x7f
            l = int.from_bytes(der[p + 2:p + 2 + n], 'big')
            h += n
        return tag, p + h, p + h + l

    _, s, e = tlv(i + len(pbes2))              # PBES2-params
    _, kdf, kdf_e = tlv(s)                     # keyDerivationFunc
    _, oid_s, oid_e = tlv(kdf)
    _, ps, pe = tlv(oid_e)                     # PBKDF2-params
    _, ss, se = tlv(ps)
    salt = der[ss:se]
    _, is_, ie = tlv(se)
    iters = int.from_bytes(der[is_:ie], 'big')
    _, enc, enc_e = tlv(kdf_e)                 # encryptionScheme
    _, o2, o2e = tlv(enc)
    _, ivs, ive = tlv(o2e)
    iv = der[ivs:ive]
    _, cs, ce = tlv(e)                         # encryptedData OCTET STRING
    return salt, iters, iv, der[cs:ce]


if __name__ == '__main__':
    main()
