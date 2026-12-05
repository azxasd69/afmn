use std::collections::BTreeMap;

use crate::error::{Error, Result};

/// Значение bencode (BEP 3). Словарь сортируется по ключу при кодировании.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Int(i64),
    Bytes(Vec<u8>),
    List(Vec<Value>),
    Dict(BTreeMap<Vec<u8>, Value>),
}

impl Value {
    pub fn text(text: &str) -> Self {
        Value::Bytes(text.as_bytes().to_vec())
    }

    pub fn dict() -> Self {
        Value::Dict(BTreeMap::new())
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Bytes(bytes) => std::str::from_utf8(bytes).ok(),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(value) => Some(*value),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Dict(map) => map.get(key.as_bytes()),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(items) => Some(items),
            _ => None,
        }
    }

    pub fn insert(&mut self, key: &str, value: Value) {
        if let Value::Dict(map) = self {
            map.insert(key.as_bytes().to_vec(), value);
        }
    }
}

pub fn encode(value: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    write_value(value, &mut out);
    out
}

fn write_value(value: &Value, out: &mut Vec<u8>) {
    match value {
        Value::Int(number) => {
            out.push(b'i');
            out.extend_from_slice(number.to_string().as_bytes());
            out.push(b'e');
        }
        Value::Bytes(bytes) => {
            out.extend_from_slice(bytes.len().to_string().as_bytes());
            out.push(b':');
            out.extend_from_slice(bytes);
        }
        Value::List(items) => {
            out.push(b'l');
            for item in items {
                write_value(item, out);
            }
            out.push(b'e');
        }
        Value::Dict(map) => {
            out.push(b'd');
            for (key, item) in map {
                out.extend_from_slice(key.len().to_string().as_bytes());
                out.push(b':');
                out.extend_from_slice(key);
                write_value(item, out);
            }
            out.push(b'e');
        }
    }
}

pub fn decode(data: &[u8]) -> Result<(Value, usize)> {
    let mut index = 0;
    let value = parse(data, &mut index)?;
    Ok((value, index))
}

pub fn decode_all(data: &[u8]) -> Result<Value> {
    let (value, used) = decode(data)?;
    if used != data.len() {
        return Err(Error::Msg("лишние байты после значения bencode".into()));
    }
    Ok(value)
}

fn parse(data: &[u8], index: &mut usize) -> Result<Value> {
    let byte = *data
        .get(*index)
        .ok_or_else(|| Error::Msg("неожиданный конец bencode".into()))?;
    match byte {
        b'i' => {
            *index += 1;
            let end = find(data, *index, b'e')?;
            let text = std::str::from_utf8(&data[*index..end])
                .map_err(|_| Error::Msg("целое не в UTF-8".into()))?;
            let value = text
                .parse::<i64>()
                .map_err(|_| Error::Msg(format!("плохое целое: {text}")))?;
            *index = end + 1;
            Ok(Value::Int(value))
        }
        b'l' => {
            *index += 1;
            let mut items = Vec::new();
            while data.get(*index) != Some(&b'e') {
                items.push(parse(data, index)?);
            }
            *index += 1;
            Ok(Value::List(items))
        }
        b'd' => {
            *index += 1;
            let mut map = BTreeMap::new();
            while data.get(*index) != Some(&b'e') {
                let key = match parse(data, index)? {
                    Value::Bytes(bytes) => bytes,
                    _ => return Err(Error::Msg("ключ словаря должен быть строкой".into())),
                };
                let value = parse(data, index)?;
                map.insert(key, value);
            }
            *index += 1;
            Ok(Value::Dict(map))
        }
        b'0'..=b'9' => {
            let colon = find(data, *index, b':')?;
            let text = std::str::from_utf8(&data[*index..colon])
                .map_err(|_| Error::Msg("длина не в ASCII".into()))?;
            let length = text
                .parse::<usize>()
                .map_err(|_| Error::Msg(format!("плохая длина: {text}")))?;
            let start = colon + 1;
            let end = start
                .checked_add(length)
                .ok_or_else(|| Error::Msg("длина выходит за пределы".into()))?;
            if end > data.len() {
                return Err(Error::Msg("строка bencode короче заявленной".into()));
            }
            *index = end;
            Ok(Value::Bytes(data[start..end].to_vec()))
        }
        other => Err(Error::Msg(format!("неизвестный тег bencode: {other}"))),
    }
}

fn find(data: &[u8], from: usize, needle: u8) -> Result<usize> {
    data[from..]
        .iter()
        .position(|byte| *byte == needle)
        .map(|offset| from + offset)
        .ok_or_else(|| Error::Msg("незакрытое значение bencode".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_scalars() {
        assert_eq!(encode(&Value::Int(42)), b"i42e");
        assert_eq!(encode(&Value::text("spam")), b"4:spam");
    }

    #[test]
    fn encodes_nested_and_sorts_keys() {
        let mut dict = Value::dict();
        dict.insert("b", Value::Int(2));
        dict.insert("a", Value::List(vec![Value::text("x"), Value::Int(1)]));
        assert_eq!(encode(&dict), b"d1:al1:xi1ee1:bi2ee");
    }

    #[test]
    fn roundtrip() {
        let mut dict = Value::dict();
        dict.insert("t", Value::text("aa"));
        dict.insert("y", Value::text("q"));
        dict.insert("q", Value::text("ping"));
        let bytes = encode(&dict);
        assert_eq!(decode_all(&bytes).unwrap(), dict);
    }

    #[test]
    fn binary_strings_survive() {
        let payload = vec![0u8, 255, 10, 0];
        let value = Value::List(vec![Value::Bytes(payload.clone())]);
        let decoded = decode_all(&encode(&value)).unwrap();
        assert_eq!(decoded, Value::List(vec![Value::Bytes(payload)]));
    }

    #[test]
    fn rejects_bad_input() {
        assert!(decode_all(b"i12").is_err());
        assert!(decode_all(b"5:abc").is_err());
        assert!(decode_all(b"i1ei2e").is_err());
        assert!(decode_all(b"d1:ai1e").is_err());
    }
}
