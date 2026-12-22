//! Verify the CRX3 publisher proof and the extension ID before reading the ZIP.
use anyhow::{ensure, Context, Result};
use prost::Message;
use ring::digest::{digest, SHA256};
use rustls_pki_types::SubjectPublicKeyInfoDer;
use webpki::RawPublicKeyEntity;

#[derive(Message)]
struct Header {
    #[prost(message, repeated, tag = "2")]
    rsa: Vec<Proof>,
    #[prost(message, repeated, tag = "3")]
    p256: Vec<Proof>,
    #[prost(bytes = "vec", tag = "10000")]
    signed: Vec<u8>,
}

#[derive(Message)]
struct Proof {
    #[prost(bytes = "vec", tag = "1")]
    public_key: Vec<u8>,
    #[prost(bytes = "vec", tag = "2")]
    signature: Vec<u8>,
}

#[derive(Message)]
struct Identity {
    #[prost(bytes = "vec", tag = "1")]
    id: Vec<u8>,
}

fn id(hash: &[u8]) -> String {
    hash.iter()
        .flat_map(|b| [char::from(b'a' + (b >> 4)), char::from(b'a' + (b & 15))])
        .collect()
}

pub(super) fn verified<'a>(input: &'a [u8], expected: Option<&str>) -> Result<(&'a [u8], String)> {
    ensure!(
        input.starts_with(b"Cr24\x03\0\0\0") && input.len() >= 12,
        "expected a CRX3 package"
    );
    let len = u32::from_le_bytes(input[8..12].try_into()?) as usize;
    ensure!(
        len <= 1024 * 1024 && input.len() > 12 + len,
        "invalid CRX3 header size"
    );
    let (header, zip) = input[12..].split_at(len);
    let header = Header::decode(header).map_err(|_| anyhow::anyhow!("invalid CRX3 header"))?;
    ensure!(
        header.signed.len() <= 65536 && header.rsa.len() + header.p256.len() <= 16,
        "invalid CRX3 proofs"
    );
    let identity =
        Identity::decode(&*header.signed).map_err(|_| anyhow::anyhow!("invalid CRX3 identity"))?;
    ensure!(identity.id.len() == 16, "missing CRX3 identity");
    let name = id(&identity.id);
    ensure!(
        expected.is_none_or(|value| value == name),
        "unexpected extension ID"
    );
    let mut message = Vec::with_capacity(20 + header.signed.len() + zip.len());
    message.extend_from_slice(b"CRX3 SignedData\0");
    message.extend_from_slice(&(header.signed.len() as u32).to_le_bytes());
    message.extend_from_slice(&header.signed);
    message.extend_from_slice(zip);
    for (proofs, algorithm) in [
        (header.rsa, webpki::ring::RSA_PKCS1_2048_8192_SHA256),
        (header.p256, webpki::ring::ECDSA_P256_SHA256),
    ] {
        for proof in proofs {
            if digest(&SHA256, &proof.public_key).as_ref()[..16] != identity.id {
                continue;
            }
            let spki = SubjectPublicKeyInfoDer::from(proof.public_key.as_slice());
            let publisher =
                RawPublicKeyEntity::try_from(&spki).context("invalid CRX3 publisher key")?;
            if publisher
                .verify_signature(algorithm, &message, &proof.signature)
                .is_ok()
            {
                return Ok((zip, name));
            }
        }
    }
    anyhow::bail!("CRX3 publisher signature verification failed")
}

#[cfg(all(test, target_arch = "x86_64", any(windows, target_os = "linux")))]
mod tests {
    use super::*;
    use ring::{
        rand::SystemRandom,
        signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING},
    };
    #[test]
    fn signed_package_requires_matching_publisher_and_intact_payload() {
        let rng = SystemRandom::new();
        let algorithm = &ECDSA_P256_SHA256_ASN1_SIGNING;
        let bytes = EcdsaKeyPair::generate_pkcs8(algorithm, &rng).unwrap();
        let pair = EcdsaKeyPair::from_pkcs8(algorithm, bytes.as_ref(), &rng).unwrap();
        // DER SubjectPublicKeyInfo for an uncompressed P-256 point.
        let mut public_key=b"\x30\x59\x30\x13\x06\x07\x2a\x86\x48\xce\x3d\x02\x01\x06\x08\x2a\x86\x48\xce\x3d\x03\x01\x07\x03\x42\0".to_vec();
        public_key.extend_from_slice(pair.public_key().as_ref());
        let hash = digest(&SHA256, &public_key);
        let expected = id(&hash.as_ref()[..16]);
        let signed = Identity {
            id: hash.as_ref()[..16].to_vec(),
        }
        .encode_to_vec();
        let payload = b"PK\x03\x04fixture";
        let mut message = b"CRX3 SignedData\0\x12\0\0\0".to_vec();
        message.extend_from_slice(&signed);
        message.extend_from_slice(payload);
        let signature = pair.sign(&rng, &message).unwrap().as_ref().to_vec();
        let header = Header {
            rsa: vec![],
            p256: vec![Proof {
                public_key,
                signature,
            }],
            signed,
        }
        .encode_to_vec();
        let mut package = b"Cr24\x03\0\0\0".to_vec();
        package.extend_from_slice(&(header.len() as u32).to_le_bytes());
        package.extend_from_slice(&header);
        package.extend_from_slice(payload);
        assert_eq!(verified(&package, Some(&expected)).unwrap().0, payload);
        assert!(verified(&package, Some("other")).is_err());
        package.pop();
        assert!(verified(&package, None).is_err());
        assert!(verified(&package[..10], None).is_err());
    }
}
