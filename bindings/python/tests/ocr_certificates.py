"""A private authority for the loopback OCR servers, never added to the system store."""

from datetime import datetime, timedelta, timezone
from ipaddress import ip_address

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.x509.oid import ExtendedKeyUsageOID, NameOID


def make_certificates(folder):
    def subject(name):
        return x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, name)])

    def key():
        return ec.generate_private_key(ec.SECP256R1())

    now = datetime.now(timezone.utc)
    issuer = subject("DocTwill loopback tests")
    authority = key()

    def issue(name, public, start, end):
        return (
            x509.CertificateBuilder()
            .subject_name(name)
            .issuer_name(issuer)
            .public_key(public)
            .serial_number(x509.random_serial_number())
            .not_valid_before(start)
            .not_valid_after(end)
        )

    def save(name, builder):
        cert = builder.sign(authority, hashes.SHA256())
        (folder / f"{name}.pem").write_bytes(cert.public_bytes(serialization.Encoding.PEM))

    root = issue(issuer, authority.public_key(), now - timedelta(days=400), now + timedelta(days=365))
    root = root.add_extension(x509.BasicConstraints(ca=True, path_length=0), critical=True)
    root = root.add_extension(x509.KeyUsage(False, False, False, False, False, True, True, None, None), True)
    save("authority", root)
    for name in ("localhost", "other", "expired"):
        host = "other.example" if name == "other" else "localhost"
        names = [x509.DNSName(host)]
        if host == "localhost":
            names.append(x509.IPAddress(ip_address("127.0.0.1")))
        private = key()
        end = now + timedelta(days=-1 if name == "expired" else 364)
        leaf = issue(subject(host), private.public_key(), end - timedelta(days=365), end)
        leaf = leaf.add_extension(x509.BasicConstraints(ca=False, path_length=None), critical=True)
        leaf = leaf.add_extension(x509.SubjectAlternativeName(names), critical=False)
        leaf = leaf.add_extension(x509.ExtendedKeyUsage([ExtendedKeyUsageOID.SERVER_AUTH]), critical=False)
        save(name, leaf)
        (folder / f"{name}.key").write_bytes(
            private.private_bytes(
                serialization.Encoding.PEM,
                serialization.PrivateFormat.PKCS8,
                serialization.NoEncryption(),
            )
        )
    return folder
