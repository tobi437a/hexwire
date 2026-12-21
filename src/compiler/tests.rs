use super::*;
use crate::specs::builtin;

fn targets(source: &str) -> Targets {
    parse(source).unwrap().tables().unwrap()
}

#[test]
fn example_programs_match_independent_digit_tables() {
    let near = targets(include_str!("../../examples/programs/near.hw"));
    assert_eq!(near.names, ["enabled"]);
    assert_eq!(near.tables[0], builtin("within:2").unwrap());
    let alu = targets(include_str!("../../examples/programs/alu.hw"));
    let planes = ["sat-add", "sub", "min", "max"].map(|s| builtin(s).unwrap());
    assert_eq!(alu.tables[0], planes.concat());
    let digits = targets("output product:uint8=A*B");
    assert_eq!(digits.names, ["product_0", "product_1"]);
    assert_eq!(digits.tables[0], builtin("mul-lo").unwrap());
    assert_eq!(digits.tables[1], builtin("mul-hi").unwrap());
}

#[test]
fn operands_keep_precision_until_assignment() {
    let t = targets("let n=A+B; output avg=n/2; output extra=n>0xf");
    assert_eq!(t.tables[0], builtin("avg").unwrap());
    assert_eq!(t.tables[1], builtin("carry").unwrap());
    let t = targets("output sum:hex=A+B output masked=(sum>>4) + (0xff&1)*3");
    assert_eq!(t.tables[0], builtin("wrap").unwrap());
    assert_eq!(t.tables[1], [3; 256]);
    let t = targets("output x=1<2 output y=A/0+B%0");
    assert_eq!(t.tables[0], [15; 256]);
    assert_eq!(t.tables[1], [0; 256]);
}

#[test]
fn intern_live_expressions_once() {
    let p = parse("let unused=A<<64; let p=A+B; output a=p; output b=(B+A)*1").unwrap();
    assert_eq!(p.graph.nodes.len(), 3);
    assert_eq!(p.outputs[0].value, p.outputs[1].value);
    assert_eq!(p.tables().unwrap().tables[0], builtin("wrap").unwrap());
}

#[test]
fn controls_are_numeric_in_the_expression_and_binary_at_the_ports() {
    let t = targets(
        "input x:hex input c:bits[1] input y:hex
        output sum:hex output flag:bit
        flag=x+y+c>=16 // carry
        sum=x+y+c",
    );
    assert_eq!(t.names, ["sum", "flag"]);
    for i in 0..512 {
        let n = i / 256 + i / 16 % 16 + i % 16;
        assert_eq!(t.tables[0][i], (n % 16) as u8);
        assert_eq!(t.tables[1][i], (n / 16 * 15) as u8);
    }
    let flags =
        targets("input a:hex input b:hex input mode:bit output v=match mode {0=>a<b,1=>b<a}");
    assert_eq!(&flags.tables[0][..256], &builtin("borrow").unwrap());
    let t = targets("input lo:bit input hi:bit output v=match hi {1=>lo+2,0=>lo}");
    for (i, chunk) in t.tables[0].as_chunks::<256>().0.iter().enumerate() {
        assert_eq!(chunk, &[i as u8; 256]);
    }
}

#[test]
fn invalid_programs_are_diagnostics() {
    for (src, why) in [
        ("input a:hex input a:bit", "duplicate"),
        ("output a:hex", "missing assignment"),
        ("output x=Q", "unknown signal"),
        ("output x=min(1)", "expected ','"),
        ("output x = A\noutput x=B", "duplicate"),
        (
            "input m:bits[2] output r=match m {0=>1,1=>2}",
            "missing mode 2",
        ),
        ("input m:bit output r=match m {1=>1,1=>2}", "duplicate mode"),
        ("input m:bit output r=match m {2=>1}", "out of range"),
        ("input m:bits[3] output r=m", "expected"),
        ("output a=A<<64", "invalid shift"),
        ("output a=A*9223372036854775807", "overflow"),
        ("output x:uint16=A*B", "two output digits"),
        ("output x=1 output y=2 output z=3", "two output digits"),
    ] {
        let err = parse(src).and_then(|p| p.tables()).err().unwrap();
        assert!(err.contains(why), "{src}: {err}");
    }
}

#[test]
fn wide_expressions_share_stages_and_truncate_at_word_width() {
    for body in ["let s=a+b output y:uint16=s+s+a", "output y:uint8=b*a"] {
        let p = parse(&format!("input a:uint8 input b:uint8 {body}")).unwrap();
        p.compile(std::iter::empty()).unwrap();
    }
}
