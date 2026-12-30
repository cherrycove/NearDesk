//! Physical ANSI positions and layout-independent virtual codes (Events.h).
use neardesk_protocol::PhysicalKey::{self, *};

macro_rules! keys {
    ($($key:ident=$value:literal),+ $(,)?)=>{
        pub fn code(key:PhysicalKey)->u16{match key{$($key=>$value,)+}}
        #[test]
        fn complete_and_unique(){
            let keys=[$($key,)+];
            let values:std::collections::HashSet<_>=keys.map(code).into_iter().collect();
            assert_eq!(values.len(),keys.len());
            assert_eq!(keys.len(),83);
        }
    }
}
keys! {
    A=0,S=1,D=2,F=3,H=4,G=5,Z=6,X=7,C=8,V=9,B=11,Q=12,W=13,E=14,R=15,Y=16,T=17,
    Digit1=18,Digit2=19,Digit3=20,Digit4=21,Digit6=22,Digit5=23,Equal=24,Digit9=25,
    Digit7=26,Minus=27,Digit8=28,Digit0=29,BracketRight=30,O=31,U=32,BracketLeft=33,
    I=34,P=35,Enter=36,L=37,J=38,Quote=39,K=40,Semicolon=41,Backslash=42,
    Comma=43,Slash=44,N=45,M=46,Period=47,Tab=48,Space=49,Backquote=50,Backspace=51,
    Escape=53,MetaRight=54,MetaLeft=55,ShiftLeft=56,CapsLock=57,AltLeft=58,
    ControlLeft=59,ShiftRight=60,AltRight=61,ControlRight=62,
    F5=96,F6=97,F7=98,F3=99,F8=100,F9=101,F11=103,F10=109,F12=111,
    Insert=114,Home=115,PageUp=116,Delete=117,F4=118,End=119,F2=120,PageDown=121,
    F1=122,ArrowLeft=123,ArrowRight=124,ArrowDown=125,ArrowUp=126,
}

#[test]
fn representative_positions() {
    assert_eq!(
        [
            A,
            Z,
            Digit0,
            Minus,
            Quote,
            Backslash,
            F1,
            F12,
            Backspace,
            Delete,
            Insert,
            ArrowUp,
            MetaRight,
            ControlLeft
        ]
        .map(code),
        [0, 6, 29, 27, 39, 42, 122, 111, 51, 117, 114, 126, 54, 59]
    );
}
