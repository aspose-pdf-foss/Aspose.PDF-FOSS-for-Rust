#!/bin/sh
# Certificates for signature_appearance trap 3: a subject of five
# attributes, two of them non-ASCII UTF8Strings, and one whose O holds a
# comma. Self-signed, RSA 2048, PFX password pass123.
set -e
cd "$(dirname "$0")"
t=$(mktemp -d)
printf '[req]\ndistinguished_name=dn\nprompt=no\nutf8=yes\nstring_mask=utf8only\n[dn]\nC=DE\nO=Example Org\nOU=Signing\nCN=J\303\266rg M\303\274ller\nemailAddress=jm@example.org\n' > "$t/five.cnf"
printf '[req]\ndistinguished_name=dn\nprompt=no\nutf8=yes\nstring_mask=utf8only\n[dn]\nC=US\nO=Acme, Inc.\nCN=Tess Q Ter\n' > "$t/comma.cnf"
for n in five comma; do
  openssl req -x509 -newkey rsa:2048 -nodes -keyout "$t/$n.key" -out "$t/$n.crt" -days 3650 -config "$t/$n.cnf"
done
openssl pkcs12 -export -inkey "$t/five.key" -in "$t/five.crt" -out five_attributes.p12 -passout pass:pass123
openssl pkcs12 -export -inkey "$t/comma.key" -in "$t/comma.crt" -out comma_value.p12 -passout pass:pass123
rm -r "$t"
