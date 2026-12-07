//! The budget of data that decodes to far more than its size.

use ozaru_engine::base::{ErrorKind, Limit, Limits};
use ozaru_engine::filters::deflate_zlib;
use ozaru_engine::syntax::ObjectId;
use ozaru_engine::xref::Resolver;

mod common;
use common::{file_with, stream_object};

const SIZE: usize = 20 << 20;

fn bomb() -> String {
    let hex: String = deflate_zlib(&vec![0; SIZE], 9)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    stream_object("/Filter [/ASCIIHexDecode /FlateDecode]", &format!("{hex}>"))
}

fn sample() -> Vec<u8> {
    file_with(&[
        (1, "<< /Type /Catalog /Pages 2 0 R >>".to_string()),
        (2, "<< /Type /Pages /Kids [] /Count 0 >>".to_string()),
        (3, bomb()),
        (4, stream_object("", "plain data")),
    ])
}

#[test]
fn data_made_to_grow_runs_out_of_the_budget_and_other_data_doesnt() {
    let data = sample();
    let limits = Limits {
        max_expansion: SIZE,
        ..Limits::default()
    };
    let mut resolver = Resolver::open(&data, limits).unwrap();
    let id = ObjectId::new(3, 0);
    assert_eq!(resolver.stream_data(id).unwrap().data.len(), SIZE);
    let error = resolver.stream_data(id).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded(Limit::Expansion));
    let plain = resolver.stream_data(ObjectId::new(4, 0)).unwrap();
    assert_eq!(plain.data, b"plain data");
}

#[test]
fn the_default_budget_reads_large_data_many_times() {
    let data = sample();
    let mut resolver = Resolver::open(&data, Limits::default()).unwrap();
    for _ in 0..10 {
        let decoded = resolver.stream_data(ObjectId::new(3, 0)).unwrap();
        assert_eq!(decoded.data.len(), SIZE);
    }
}
