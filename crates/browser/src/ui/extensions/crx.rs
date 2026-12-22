//! Verify the publisher signature and extension ID before reading the ZIP.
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
    // Only local files may use the previous Bun version's RSA/SHA-256
    // variant of CRX2. Store downloads always require CRX3 and a matching ID.
    if expected.is_none() && input.starts_with(b"Cr24\x02\0\0\0") {
        ensure!(input.len() >= 16, "truncated CRX2 header");
        let key_len = u32::from_le_bytes(input[8..12].try_into()?) as usize;
        let sig_len = u32::from_le_bytes(input[12..16].try_into()?) as usize;
        ensure!(
            (1..=65536).contains(&key_len)
                && (256..=1024).contains(&sig_len)
                && input.len() > 16 + key_len + sig_len,
            "invalid CRX2 header size"
        );
        let (key, rest) = input[16..].split_at(key_len);
        let (signature, zip) = rest.split_at(sig_len);
        let spki = SubjectPublicKeyInfoDer::from(key);
        let publisher =
            RawPublicKeyEntity::try_from(&spki).context("invalid CRX2 publisher key")?;
        publisher
            .verify_signature(webpki::ring::RSA_PKCS1_2048_8192_SHA256, zip, signature)
            .context("CRX2 publisher signature verification failed")?;
        return Ok((zip, id(&digest(&SHA256, key).as_ref()[..16])));
    }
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
    fn legacy_local_extension_requires_a_valid_publisher_signature() {
        use super::super::Extension;
        use base64::{engine::general_purpose::STANDARD, Engine};
        // A two-file MV2 ZIP signed with OpenSSL (RSA-2048/SHA-256). Only
        // the public key, signature and ZIP are included in this fixture.
        let package = STANDARD.decode(concat!(
            "Q3IyNAIAAAAmAQAAAAEAADCCASIwDQYJKoZIhvcNAQEBBQADggEPADCCAQoCggEBAJ8jkwdD0ABYKEaHsx0YZyFV",
            "2Whtrmw0DevBnwEZhnETBl/kZKWl08ZSOv50Sm7yEiu7Rr8/5DMIYi+gyGySHqAMk0nY4WcrO1FkLcVr9FjVnlkc",
            "n1Fqtl72AgZlO/SiQHktVszDspTTZvuAuQ8340z0lOl2SET5T++F9887mG9XU5qLXbm82XCKjkhYmP/rONtbh1O9",
            "bRoaFrA7VP1dCwHo4/ukThvc2TClWxWsFoiDe626P9AFfVWmnj8Wx5DDLmcKPW3+ZWX94YcwRzqVzPIPD9UbnIUc",
            "zJWhRJwtJ5utnJ7JqvBcx+9wJTjbIvZszasV4pDEaeKcW79nSphiCU8CAwEAAX9jFOuaYIDyrmZuSHiYsg9mYjdf",
            "fyjrqaAEi7DuV5VQZUIe+sjSOXIoXA5/rlecb5oWH+9c5O8sKJg4STouGFjP8N88FceeTX14mJ05++17tfSfSaKM",
            "AG0dv1DbGQqQIeZxyd2Mf1Gs/kYef3+EJuSwKJXsaJSoSbMNQ/8+DmsqxzHvfSpnQ8aAzFedsQm7NBZ3pzDOGsv1",
            "XtDci+UV4i+uNhb+LCa/CT2iv0DBccJkrdl7jUtG1cI/2DPwasoogP/bu97YCiyeUSKB4pSJYippTZEYZ1iTDL6Z",
            "CMKZpwgKUeAuDdJwuJYQlt3H6wmQa6ONAxdwT/8UA1OWePUQZntQSwMEFAAAAAAAAAAhAPaMRUdpAAAAaQAAAA0A",
            "AABtYW5pZmVzdC5qc29ueyJtYW5pZmVzdF92ZXJzaW9uIjoyLCJuYW1lIjoiQnVuIExvY2FsIiwidmVyc2lvbiI6",
            "IjEuMCIsImJyb3dzZXJfYWN0aW9uIjp7ImRlZmF1bHRfcG9wdXAiOiJwYW5lbC5odG1sIn19UEsDBBQAAAAAAAAA",
            "IQDNm2o4CgAAAAoAAAAKAAAAcGFuZWwuaHRtbDxwPkJ1bjwvcD5QSwECFAAUAAAAAAAAACEA9oxFR2kAAABpAAAA",
            "DQAAAAAAAAAAAAAAgAEAAAAAbWFuaWZlc3QuanNvblBLAQIUABQAAAAAAAAAIQDNm2o4CgAAAAoAAAAKAAAAAAAA",
            "AAAAAACAAZQAAABwYW5lbC5odG1sUEsFBgAAAAACAAIAcwAAAMYAAAAAAA=="
        )).unwrap();
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("local.crx");
        std::fs::write(&path, &package).unwrap();
        let ext = Extension::read(&path).unwrap();
        let name = "jgbkfgabpolgibghfioabipbcgapaikm";
        assert_eq!(ext.publisher.as_deref(), Some(name));
        assert_eq!(ext.popup.unwrap().entry, "panel.html");
        // The store requests CRX3 and must reject a format downgrade.
        assert!(Extension::package(&path, &package, Some(name)).is_err());
        for offset in [100, 400, 700] {
            let mut changed = package.clone();
            changed[offset] ^= 1;
            assert!(verified(&changed, None).is_err());
        }
        for n in [8, 12, 15, 16, 309, 565, 566] {
            assert!(verified(&package[..n], None).is_err());
        }
        for start in [8, 12] {
            let mut bad = package.clone();
            bad[start..start + 4].fill(0xff);
            assert!(verified(&bad, None).is_err());
        }
    }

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
