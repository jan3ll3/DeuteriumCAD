//! Hashing any serialisable value without building its text: a serde
//! serializer that feeds every field straight into a [`Hasher`].
//!
//! Regeneration signatures used to hash the RON text of each feature; for a
//! sketch with tens of thousands of entities formatting every number took
//! most of a regeneration that changed nothing. Values that serialise the
//! same hash the same; the variant and field structure is part of the hash
//! (names of structs and fields are not, their order is).

use serde::ser::{self, Serialize};
use std::hash::{Hash, Hasher};

/// Feeds `value` into `h`.
pub fn hash_value<T: Serialize + ?Sized, H: Hasher>(value: &T, h: &mut H) {
    // A serializer that cannot fail; `Err` is never produced.
    let _ = value.serialize(HashSer { h });
}

/// The error type of [`HashSer`] (never produced).
#[derive(Debug)]
pub struct Never;

impl std::fmt::Display for Never {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("hashing cannot fail")
    }
}

impl std::error::Error for Never {}

impl ser::Error for Never {
    fn custom<T: std::fmt::Display>(_: T) -> Self {
        Never
    }
}

struct HashSer<'a, H: Hasher> {
    h: &'a mut H,
}

macro_rules! tag {
    ($self:ident, $t:expr) => {
        ($t as u8).hash($self.h)
    };
}

impl<'a, H: Hasher> ser::Serializer for HashSer<'a, H> {
    type Ok = ();
    type Error = Never;
    type SerializeSeq = Self;
    type SerializeTuple = Self;
    type SerializeTupleStruct = Self;
    type SerializeTupleVariant = Self;
    type SerializeMap = Self;
    type SerializeStruct = Self;
    type SerializeStructVariant = Self;

    fn serialize_bool(self, v: bool) -> Result<(), Never> {
        tag!(self, 1);
        v.hash(self.h);
        Ok(())
    }
    fn serialize_i8(self, v: i8) -> Result<(), Never> {
        self.serialize_i64(v as i64)
    }
    fn serialize_i16(self, v: i16) -> Result<(), Never> {
        self.serialize_i64(v as i64)
    }
    fn serialize_i32(self, v: i32) -> Result<(), Never> {
        self.serialize_i64(v as i64)
    }
    fn serialize_i64(self, v: i64) -> Result<(), Never> {
        tag!(self, 2);
        v.hash(self.h);
        Ok(())
    }
    fn serialize_u8(self, v: u8) -> Result<(), Never> {
        self.serialize_u64(v as u64)
    }
    fn serialize_u16(self, v: u16) -> Result<(), Never> {
        self.serialize_u64(v as u64)
    }
    fn serialize_u32(self, v: u32) -> Result<(), Never> {
        self.serialize_u64(v as u64)
    }
    fn serialize_u64(self, v: u64) -> Result<(), Never> {
        tag!(self, 3);
        v.hash(self.h);
        Ok(())
    }
    fn serialize_f32(self, v: f32) -> Result<(), Never> {
        self.serialize_f64(v as f64)
    }
    fn serialize_f64(self, v: f64) -> Result<(), Never> {
        tag!(self, 4);
        // −0 and 0 serialise as different text too; NaNs by their bits.
        v.to_bits().hash(self.h);
        Ok(())
    }
    fn serialize_char(self, v: char) -> Result<(), Never> {
        tag!(self, 5);
        v.hash(self.h);
        Ok(())
    }
    fn serialize_str(self, v: &str) -> Result<(), Never> {
        tag!(self, 6);
        v.hash(self.h);
        Ok(())
    }
    fn serialize_bytes(self, v: &[u8]) -> Result<(), Never> {
        tag!(self, 7);
        v.hash(self.h);
        Ok(())
    }
    fn serialize_none(self) -> Result<(), Never> {
        tag!(self, 8);
        Ok(())
    }
    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<(), Never> {
        tag!(self, 9);
        value.serialize(self)
    }
    fn serialize_unit(self) -> Result<(), Never> {
        tag!(self, 10);
        Ok(())
    }
    fn serialize_unit_struct(self, _: &'static str) -> Result<(), Never> {
        self.serialize_unit()
    }
    fn serialize_unit_variant(
        self,
        _: &'static str,
        index: u32,
        _: &'static str,
    ) -> Result<(), Never> {
        tag!(self, 11);
        index.hash(self.h);
        Ok(())
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        value: &T,
    ) -> Result<(), Never> {
        value.serialize(self)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        index: u32,
        _: &'static str,
        value: &T,
    ) -> Result<(), Never> {
        tag!(self, 12);
        index.hash(self.h);
        value.serialize(self)
    }
    fn serialize_seq(self, len: Option<usize>) -> Result<Self, Never> {
        tag!(self, 13);
        len.hash(self.h);
        Ok(self)
    }
    fn serialize_tuple(self, len: usize) -> Result<Self, Never> {
        tag!(self, 14);
        len.hash(self.h);
        Ok(self)
    }
    fn serialize_tuple_struct(self, _: &'static str, len: usize) -> Result<Self, Never> {
        self.serialize_tuple(len)
    }
    fn serialize_tuple_variant(
        self,
        _: &'static str,
        index: u32,
        _: &'static str,
        len: usize,
    ) -> Result<Self, Never> {
        tag!(self, 15);
        index.hash(self.h);
        len.hash(self.h);
        Ok(self)
    }
    fn serialize_map(self, len: Option<usize>) -> Result<Self, Never> {
        tag!(self, 16);
        len.hash(self.h);
        Ok(self)
    }
    fn serialize_struct(self, _: &'static str, len: usize) -> Result<Self, Never> {
        tag!(self, 17);
        len.hash(self.h);
        Ok(self)
    }
    fn serialize_struct_variant(
        self,
        _: &'static str,
        index: u32,
        _: &'static str,
        len: usize,
    ) -> Result<Self, Never> {
        tag!(self, 18);
        index.hash(self.h);
        len.hash(self.h);
        Ok(self)
    }
}

impl<'a, H: Hasher> HashSer<'a, H> {
    fn child(&mut self) -> HashSer<'_, H> {
        HashSer { h: self.h }
    }
}

impl<'a, H: Hasher> ser::SerializeSeq for HashSer<'a, H> {
    type Ok = ();
    type Error = Never;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), Never> {
        v.serialize(self.child())
    }
    fn end(self) -> Result<(), Never> {
        Ok(())
    }
}

impl<'a, H: Hasher> ser::SerializeTuple for HashSer<'a, H> {
    type Ok = ();
    type Error = Never;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), Never> {
        v.serialize(self.child())
    }
    fn end(self) -> Result<(), Never> {
        Ok(())
    }
}

impl<'a, H: Hasher> ser::SerializeTupleStruct for HashSer<'a, H> {
    type Ok = ();
    type Error = Never;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), Never> {
        v.serialize(self.child())
    }
    fn end(self) -> Result<(), Never> {
        Ok(())
    }
}

impl<'a, H: Hasher> ser::SerializeTupleVariant for HashSer<'a, H> {
    type Ok = ();
    type Error = Never;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), Never> {
        v.serialize(self.child())
    }
    fn end(self) -> Result<(), Never> {
        Ok(())
    }
}

impl<'a, H: Hasher> ser::SerializeMap for HashSer<'a, H> {
    type Ok = ();
    type Error = Never;
    fn serialize_key<T: Serialize + ?Sized>(&mut self, k: &T) -> Result<(), Never> {
        k.serialize(self.child())
    }
    fn serialize_value<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), Never> {
        v.serialize(self.child())
    }
    fn end(self) -> Result<(), Never> {
        Ok(())
    }
}

impl<'a, H: Hasher> ser::SerializeStruct for HashSer<'a, H> {
    type Ok = ();
    type Error = Never;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        _: &'static str,
        v: &T,
    ) -> Result<(), Never> {
        v.serialize(self.child())
    }
    fn skip_field(&mut self, _: &'static str) -> Result<(), Never> {
        // A skipped field (default value) hashes as a marker, so that the
        // structure stays unambiguous.
        tag!(self, 19);
        Ok(())
    }
    fn end(self) -> Result<(), Never> {
        Ok(())
    }
}

impl<'a, H: Hasher> ser::SerializeStructVariant for HashSer<'a, H> {
    type Ok = ();
    type Error = Never;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        _: &'static str,
        v: &T,
    ) -> Result<(), Never> {
        v.serialize(self.child())
    }
    fn end(self) -> Result<(), Never> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::hash_map::DefaultHasher;

    fn h<T: Serialize>(v: &T) -> u64 {
        let mut s = DefaultHasher::new();
        hash_value(v, &mut s);
        s.finish()
    }

    #[test]
    fn equal_values_hash_equal_and_changes_show() {
        #[derive(serde::Serialize)]
        struct P {
            a: f64,
            b: Vec<(u32, String)>,
            c: Option<i8>,
        }
        let p = P {
            a: 1.5,
            b: vec![(1, "x".into())],
            c: None,
        };
        let q = P {
            a: 1.5,
            b: vec![(1, "x".into())],
            c: None,
        };
        assert_eq!(h(&p), h(&q));
        assert_ne!(h(&p), h(&P { a: 1.5000001, ..q }));
        assert_ne!(
            h(&p),
            h(&P {
                a: 1.5,
                b: vec![(1, "x".into())],
                c: Some(0)
            })
        );
        // Moving an element between neighbouring lists changes the hash.
        assert_ne!(h(&(vec![1u8, 2], vec![3u8])), h(&(vec![1u8], vec![2u8, 3])));
    }
}
