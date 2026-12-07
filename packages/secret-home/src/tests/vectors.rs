// Committed values computed by the retired Python writer at
// 1ced8a616489696479928e12f27a699f1242186e using independent primitives.
// Public fixtures only; no workspace library or helper supplies an expectation.
use super::HomeVector;

pub(super) const VECTORS: &[HomeVector] = &[
    HomeVector {
        entropy: *b"\x91\x92\x93\x94\x95\x96\x97\x98\x99\x9a\x9b\x9c\x9d\x9e\x9f\xa0\xa1\xa2\xa3\xa4\xa5\xa6\xa7\xa8\xa9\xaa\xab\xac\xad\xae\xaf\xb0",
        salt: *b"\x91\x90\x8f\x8e\x8d\x8c\x8b\x8a\x89\x88\x87\x86\x85\x84\x83\x82",
        password: b"9192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0",
        verifier: b"SCRAM-SHA-256$600000:kZCPjo2Mi4qJiIeGhYSDgg==$CkL0IxQnpDejmPsFAWukxt1k8wvMpfX3EwLsencXQMc=:Xv4bCbAwififexVus40f2foozAAurBfEL50fIIpKW30=",
    },
    HomeVector {
        entropy: *b"\x17\x18\x19\x1a\x1b\x1c\x1d\x1e\x1f\x20\x21\x22\x23\x24\x25\x26\x27\x28\x29\x2a\x2b\x2c\x2d\x2e\x2f\x30\x31\x32\x33\x34\x35\x36",
        salt: *b"\x17\x16\x15\x14\x13\x12\x11\x10\x0f\x0e\x0d\x0c\x0b\x0a\x09\x08",
        password: b"1718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f30313233343536",
        verifier: b"SCRAM-SHA-256$600000:FxYVFBMSERAPDg0MCwoJCA==$BWs00fVOE0VBrgLHB0K6eBT4vHYeOnpR/rhK/4nFJC8=:gYomU6BHmJNCk6B2Rm0KnnZR99nluLF3vC1ZrQlXcZk=",
    },
    HomeVector {
        entropy: *b"\xee\xef\xf0\xf1\xf2\xf3\xf4\xf5\xf6\xf7\xf8\xf9\xfa\xfb\xfc\xfd\xfe\xff\x00\x01\x02\x03\x04\x05\x06\x07\x08\x09\x0a\x0b\x0c\x0d",
        salt: *b"\xee\xed\xec\xeb\xea\xe9\xe8\xe7\xe6\xe5\xe4\xe3\xe2\xe1\xe0\xdf",
        password: b"eeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d",
        verifier: b"SCRAM-SHA-256$600000:7u3s6+rp6Ofm5eTj4uHg3w==$zoJlcEL9MZSbPLrc9AaKUpWTO5+Cid1HGd9QP5D5azQ=:lJ2DtktMxMiCKbLlkxlvrormkYVermOK9WHCoXE3FOw=",
    },
];
