use std::{
    env,
    io::Write,
    process::{Command, Output, Stdio},
};
use winsh::syntax::{CommandKind, parse_script};

fn run(source: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_winsh"))
        .args(["-c", source])
        .output()
        .unwrap()
}
fn cases() -> Vec<(&'static str, &'static str, i32)> {
    vec![
        (
            r#"a=(
  [3]=before
  [-1]=after
)
echo "${!a[*]}:${a[-1]}"
a=(one '' three); IFS=:; printf '<%s>' ${a[@]}; echo
printf 'a\0\0two words\0end' | { mapfile -d '' -t records; printf '<%s>' "${records[@]}"; }"#,
            "3:after\n<one><><three>\n<a><><two words><end>",
            0,
        ),
        (
            r#"x=global; f(){ local x=local; declare -g x=value; echo "$x"; }; f; echo "$x"
declare -i n=2; declare +i n; n=1+2; echo "$n"
declare -x flag=yes; declare -p flag; export -n flag; declare -p flag
declare -A m=([foo]=ok); k=foo; [[ -v 'm[$k]' ]] && echo yes; unset 'm[$k]'; echo "${#m[@]}""#,
            "local\nvalue\n1+2\ndeclare -x flag=\"yes\"\ndeclare -- flag=\"yes\"\nyes\n0\n",
            0,
        ),
        (
            r#"a=('' 'two words' '' '*')
forward(){ printf '%s:' "$#"; printf '<%s>' "$@"; echo; }
forward "${a[@]}"; forward pre"${a[@]}"post
a=(); set -- "${a[@]}"; echo "$#"; set -u; echo "${#a[@]}""#,
            "4:<><two words><><*>\n4:<pre><two words><><*post>\n0\n0\n",
            0,
        ),
        (
            r#"a=(1 2); i=0; ((a[i++]++)); a[i + 1]=3; ((a[1]+=a[2]))
echo "${a[*]}:$i:$((a[0]+a[-1]))"; [[ -v a[i] && -v a[@] ]]"#,
            "2 5 3:1:5\n",
            0,
        ),
        (
            r#"a=([2]=two [5]=five [9]=nine); echo "${a[@]:3:2}"
: "${a[4]:=four}"; echo "${!a[@]}"; unset 'a[@]'; echo "${#a[@]}"
a=(old); f(){ local -a a=("${a[@]}" new); echo "${a[*]}"; }; f; echo "${a[*]}""#,
            "five nine\n2 4 5 9\n0\nold new\nold\n",
            0,
        ),
        (
            r#"declare -ai a=(1+2 4); a[1]+=3; declare -p a; readonly -a a
unset 'a[0]' 2>/dev/null || echo blocked; echo "${a[@]}"
readonly n=2; ((n++)) 2>/dev/null || echo blocked; echo "$n""#,
            "declare -ai a=([0]=\"3\" [1]=\"7\")\nblocked\n3 7\nblocked\n2\n",
            0,
        ),
        (
            r#"IFS=: read -ra a <<'EOF'
one::two words:four:
EOF
printf '<%s>' "${a[@]}"; echo
printf 'first\nsecond\n' | { mapfile -tn1 a; read -r b; echo "${a[0]}:$b"; }"#,
            "<one><><two words><four>\nfirst:second\n",
            0,
        ),
        (
            r#"a=(one 'two words' '' '*'); a+=(last); a[1]+='!'
printf '<%s>' "${#a[@]}" "${a[@]}"
echo ":${a[-1]}:${#a[1]}:$a"
IFS=:; echo "${a[*]}"; b=("${a[@]:1:2}"); declare -p b"#,
            "<5><one><two words!><><*><last>:last:10:one\none:two words!::*:last\ndeclare -a b=([0]=\"two words!\" [1]=\"\")\n",
            0,
        ),
        (
            r#"declare -a a=([4]=four five [10]='ten words'); i=2; a[i+1]=three; unset 'a[5]'
a+=(end); echo "${!a[@]}:${a[10]}:${a[5]-gone}:${a[-2]}"
printf '<%s>' "${a[@]^^}"; echo; [[ -v a[4] && ! -v a[5] ]]"#,
            "3 4 10 11:ten words:gone:ten words\n<THREE><FOUR><TEN WORDS><END>\n",
            0,
        ),
        (
            r#"declare -A m=([name]='Ada Lovelace' ['two words']=ok); k='two words'
m["$k"]+=!; m[empty]=''; echo "${m[name]}:${m[$k]}:${#m[@]}:${m[empty]+set}"
unset 'm[name]'; echo "${m[name]:-gone}"; declare -A pairs=(first value second 'b c'); echo "${pairs[second]}""#,
            "Ada Lovelace:ok!:3:set\ngone\nb c\n",
            0,
        ),
        (
            r#"typeset -i n=1+2; n+=4; declare -u up='mixed Case'; declare -l low=HELLO; readonly v='a b'
declare -p n up low v
a=(outer); f(){ local -a a=(inner 'two words'); declare -i n=4*3; echo "${a[*]}:$n"; }; f; echo "$a:$n"
{ a+=(worker); echo "${a[*]}"; } & wait; echo "${#a[@]}""#,
            "declare -i n=\"7\"\ndeclare -u up=\"MIXED CASE\"\ndeclare -l low=\"hello\"\ndeclare -r v=\"a b\"\ninner two words:12\nouter:7\nouter worker\n1\n",
            0,
        ),
        (
            r#"mapfile -t lines <<'EOF'
first line

last
EOF
printf '<%s>' "${lines[@]}"; echo
readarray -t -s 1 -n 2 -O 1 lines <<'EOF'
ignored
next
after
tail
EOF
echo "${lines[*]}"
printf 'a:b::c' | { mapfile -d : -t; printf '<%s>' "${MAPFILE[@]}"; }
printf 'a\nb' | { readarray r; echo "${#r[0]}:${r[1]}"; }"#,
            "<first line><><last>\nfirst line next after\n<a><b><><c>2:b\n",
            0,
        ),
        (
            r#"[[ abc =~ (a|ab)(b?) ]] && printf '<%s>' "${BASH_REMATCH[@]}"
[[ 'two words' =~ ^(two words)$ ]] && echo "${BASH_REMATCH[1]}"
[[ 1/0 -eq 1 || ok ]] 2>/dev/null && echo recovered
set -u; [[ -o nounset && ! -o errexit &&
    -f Cargo.toml && Cargo.toml -ef ./Cargo.toml &&
    Cargo.toml -nt winsh_absent_file && winsh_absent_file -ot Cargo.toml ]] && echo files"#,
            "<ab><ab><>two words\nrecovered\nfiles\n",
            0,
        ),
        (
            r#"file='my dir/build.sh'; pattern='*.sh'; prefix='my dir/'
[[ $file == $pattern && $file != "$pattern" && $file = "$prefix"* ]] && echo glob
[[ 'a*b' == a\*b && 'abc' != 'a*' && abc == a[[:alpha:]]? ]] && echo literal
[[ abc < b && z > abc && -n $file && -z '' ]] && echo string
[[ -d . && -r . && ! -L . && -v file && ! -v missing_xyz ]] && echo file"#,
            "glob\nliteral\nstring\nfile\n",
            0,
        ),
        (
            r#"set -eu; n=0
[[ 1 || '' && $absent ]] && echo precedence
[[ ! ( '' || '' ) && ( 2+3 -eq 5 || $((++n)) ) ]] && echo grouped
if [[ '' && $((++n)) ]]; then echo bad; fi
[[ n -lt 1 && n+3 -ge 3 && 3 -ne 4 && 4 -gt 3 && 2 -le 2 ]] && echo "$n"
[[ '' ]]; echo unreachable"#,
            "precedence\ngrouped\n0\n",
            1,
        ),
        (
            r#"v='build v12.345!'
if [[ $v =~ (v|r)([[:digit:]]{1,2})\.([0-9]+) && ${BASH_REMATCH[1]} == v ]]; then
    echo "$BASH_REMATCH:${#BASH_REMATCH[@]}:${BASH_REMATCH[2]}:${BASH_REMATCH[3]}"
fi
[[ abc =~ ^(a|ab) ]] && printf '<%s>' "${BASH_REMATCH[@]}"
[[ abc =~ ^z ]] || echo ":${#BASH_REMATCH[@]}:${BASH_REMATCH[0]-none}""#,
            "v12.345:4:12:345\n<ab><ab>:0:none\n",
            0,
        ),
        (
            r#"s='a.b 42'; p='a.b'; re='^a[.]b[[:space:]]+([0-9]+)$'
[[ $s =~ $re ]] && echo "${BASH_REMATCH[1]}"
[[ $s =~ "$re" ]] || echo literal
[[ $s =~ ^"$p"\ ([0-9]+)$ ]] && echo "${BASH_REMATCH[1]}"
[[ axb =~ "$p" ]] || echo escaped
[[ axb =~ $p ]] && echo active
[[ a =~ (a)(b)? ]] && echo "${#BASH_REMATCH[*]}:<${BASH_REMATCH[2]-absent}>"
bad='['; [[ a =~ $bad ]] 2>/dev/null; echo "$?:$BASH_REMATCH""#,
            "42\nliteral\n42\nescaped\nactive\n3:<>\n2:a\n",
            0,
        ),
        (
            r#"command -v '[[' ']]'
trap 'echo error:$?' ERR; [[ a == b ]]; echo "$?"
[[ x =~ (x) ]]; ( [[ y =~ (y) ]] ); echo "${BASH_REMATCH[1]}"
f(){ [[ $1 =~ ^(foo|bar)$ ]]; }; f bar && echo "${BASH_REMATCH[1]}"
[[ $BASH_REMATCH == bar ]] & wait"#,
            "[[\n]]\nerror:1\n1\nx\nbar\n",
            0,
        ),
        (
            r#"s=abcdef; i=0; echo "${s:(i == 0 ? 1 : 2):3}:${s:i++:2}:$i"
((echo inner); echo outer)
((1/0)) 2>/dev/null || echo caught
trap 'echo error:$?' ERR; ((0)); echo "$?"; ! ((1)); ((0)) || echo ok"#,
            "bcd:ab:1\ninner\nouter\ncaught\nerror:1\n1\nok\n",
            0,
        ),
        (
            r#"for ((i=0;
                     i<4;
                     ++i)); do
    for x in a b; do
        ((i == 2)) && break 2
        cat <<EOF
$i$x
EOF
    done
done
echo "$i"
for ((i=2; i; i--)) { echo "$i"; }"#,
            "0a\n0b\n1a\n1b\n2\n2\n1\n",
            0,
        ),
        (
            r#"set -u; echo "$((a=b=3)):$a:$b"; echo "$((a++)):$((++a)):$((b--)):$((--b)):$a:$b"
((a *= 4, a /= 2, a %= 7, a <<= 2, a >>= 1, a |= 8, a ^= 1, a &= 7, a += 3, a -= 1))
echo "$a""#,
            "3:3:3\n3:5:3:1:5:1\n9\n",
            0,
        ),
        (
            r#"echo "$((2**3**2)):$((-2**2)):$((~0)):$((10#08 + 2#101))"
a='b+1'; b='2*3'; echo "$((a*2)):$((++a)):$a"
echo "$((0 ? 1/0 : 1 ? 2,3 : 4)):$((1 ? 7 : 1/0))""#,
            "512:4:-1:13\n14:8:8\n3:7\n",
            0,
        ),
        (
            r#"set -eu; ((i=0)) || echo zero
(( 0 && ++absent )) || echo skipped
(( 1 || i++ )); (( i == 0 ? ++i : ++absent ))
if ((i--)); then echo "$i"; fi
((i++)); echo unreachable"#,
            "zero\nskipped\n0\n",
            1,
        ),
        (
            r#"set -e; total=0; for ((i=0, j=5; i<j; i++, --j)); do
    if ((i == 1)); then continue; fi
    ((total += i+j))
done
echo "$total:$i:$j"
for ((;;)); do ((++i)); ((i == 5)) && break; done; echo "$i""#,
            "10:3:2\n5\n",
            0,
        ),
        (
            r#"for ((i=0; i<3; i++)); do
    for ((j=0; j<3; j++)); do
        ((i==1)) && continue 2
        ((j==2)) && break
        echo "$i,$j"
    done
done
for ((;0;)); do false; done; echo "empty=$?"
for ((i=0;i<2;i++)); do false; done; echo "last=$?""#,
            "0,0\n0,1\n2,0\n2,1\nempty=0\nlast=1\n",
            0,
        ),
        (
            r#"f() { local i; for ((i=$(printf 1; :); i <= $1; i += (1 + 0))) do echo "$i"; done; }
i=9; f 3 | cat; ((i++)) | cat; echo "$i"
((i = $((i+1)) << 1)); echo "$i"
((0)) && echo skipped; ! ((0))"#,
            "1\n2\n3\n9\n20\n",
            0,
        ),
        (
            r#"set -u; save=$IFS; echo "${#save}"; IFS=; set -- a '' 'b c'
printf '<%s>' $* "$*" ${*^^}
v='a b'; IFS=$save; set -- $v; echo "$#"; unset IFS; set -- $v; echo "$#""#,
            "3\n<a><b c><ab c><A><B C>2\n2\n",
            0,
        ),
        (
            r#"export IFS=,; v='a,b'; { set -- $v; echo "$#"; } & wait"#,
            "2\n",
            0,
        ),
        (
            r#"null=/dev/null; command -v printf >"$null" 2>&1 && echo present
echo hidden >>/dev/null; echo hidden &>/dev/null; cat /dev/null
read line </dev/null || echo eof; echo "empty:$(</dev/null)"
[ -e /dev/null ] && [ -r /dev/null ] && [ -w /dev/null ] && [ ! -f /dev/null ] && [ ! -s /dev/null ] && echo device"#,
            "present\neof\nempty:\ndevice\n",
            0,
        ),
        (
            r#"test -r . && [ -x . ] && [ ! -L . ] && echo dir
for op in -r -w -x -L -h; do [ "$op" '' ] || echo "$op"; done
[ ! -t 0 ] </dev/null && [ ! -t 1 ] >/dev/null && [ ! -t 2 ] 2>&- && echo redirected
echo input | { [ ! -t 0 ] && cat; }"#,
            "dir\n-r\n-w\n-x\n-L\n-h\nredirected\ninput\n",
            0,
        ),
        (
            r#"IFS=' ,'; v=' , a , ,b,c,  '; set -- $v; printf '<%s>' "$#" "$@"
x='a '; y=', b'; set -- pre$x${y}post; printf '<%s>' "$#" "$@"
v='a , b'; printf '<%s>' $v "$v""#,
            "<5><><a><><b><c><2><prea><bpost><a><b><a , b>",
            0,
        ),
        (
            r#"while IFS=' ,' read a b; do echo "<$a><$b>"; done <<'END'
  a , b ,
a , b , c ,
a , ,
a , , ,
one\ two three\ ,
a\,b , c\,d
END"#,
            "<a><b>\n<a><b , c ,>\n<a><>\n<a><, ,>\n<one two><three >\n<a,b><c,d>\n",
            0,
        ),
        (
            r#"while IFS=: read -r a b; do echo "<$a><$b>"; done <<'END'
x:y:
x:y:z:
x::y
x\:y
END
IFS= read -r a b <<'END'
  spaced words
END
echo "<$a><$b>""#,
            "<x><y>\n<x><y:z:>\n<x><:y>\n<x\\><y>\n<  spaced words><>\n",
            0,
        ),
        (
            r#"x=abc; r='\&'; echo "${x/a/$r}|${x/a/"$r"}|${x/a/\&}|${x/a/&&}""#,
            "&bc|\\&bc|&bc|aabc\n",
            0,
        ),
        (
            r#"file='src/my dir/lib.tar.gz'; echo "${file#*/}|${file##*/}|${file%.*}|${file%%.*}|${file#xyz}""#,
            "my dir/lib.tar.gz|lib.tar.gz|src/my dir/lib.tar|src/my dir/lib|src/my dir/lib.tar.gz\n",
            0,
        ),
        (
            r#"x='a*b*c'; p='a*'; echo "${x##$p}|${x##"$p"}|${x#*}|${x%\*c}|${x%[a-z]}""#,
            "|b*c|a*b*c|a*b|a*b*\n",
            0,
        ),
        (
            r#"x=ab12ab; echo "${x/ab/X}|${x//ab/X}|${x/#ab/P}|${x/%ab/S}|${x//[[:digit:]]/<&>}|${x//ab}""#,
            "X12ab|X12X|P12ab|ab12S|ab<1><2>ab|12\n",
            0,
        ),
        (
            r#"x=a/b/c; slash=/; echo "${x//\//-}|${x//"$slash"/'&'}|${x/${slash:-/}/\&}|${x//*/all}""#,
            "a-b-c|a&b&c|a&b/c|all\n",
            0,
        ),
        (
            r#"x=abcdef; n=1; echo "${x:n+1:2}|${x: -2}|${x:1:-1}|${x:99}|${x:0:0}|${x:$((n+1))}""#,
            "cd|ef|bcde|||cdef\n",
            0,
        ),
        (
            r#"x=abCD; key=x; echo "${x^}|${x^^}|${x,,}|${x^^[b]}|${!key}|${!key:1:2}"; key=absent_xyz; echo "${!key:-fallback}""#,
            "AbCD|ABCD|abcd|aBCD|abCD|bC\nfallback\n",
            0,
        ),
        (
            r#"set -- a/b 'c d' ''; printf '<%s>' "${@##*/}" "${@:2:2}"; IFS=:; echo "${*^^}""#,
            "<b><c d><><c d><>A/B:C D:\n",
            0,
        ),
        (
            r#"unset v; x='a}b'; echo "${v:-"${x#'a}'}"}" "${v:-$(printf '%s' '}')}"; echo "${v:-"${x//b/"two words"}"}""#,
            "b }\na}two words\n",
            0,
        ),
        (
            "f(){ :; }; command -v if printf f missing_winsh_command; echo $?; command -v missing_winsh_command || echo absent; echo(){ printf shadow; }; command -- echo actual",
            "if\nprintf\nf\n0\nabsent\nactual\n",
            0,
        ),
        (
            "set -- -ab -cfoo -c 'two words' -x -- tail; while getopts :abc: o; do echo \"$o:$OPTIND:${OPTARG-unset}\"; done; echo \"$o:$OPTIND:${OPTARG-unset}\"",
            "a:1:unset\nb:2:unset\nc:3:foo\nc:5:two words\n?:6:x\n?:7:unset\n",
            0,
        ),
        (
            "getopts ':ab:' o -b; echo \"$?:$o:$OPTIND:$OPTARG\"; OPTIND=1; getopts a o -a; echo \"$o:$OPTIND:${OPTARG-unset}\"; OPTIND=1; OPTERR=0; getopts a o -z; echo \"$?:$o:${OPTARG-unset}\"",
            "0:::2:b\na:2:unset\n0:?:unset\n",
            0,
        ),
        (
            "set -- -abc; getopts abc o; f(){ local OPTIND=1; getopts xy c -xy; }; f; getopts abc o; echo $o:$OPTIND; OPTIND=1; getopts abc o; echo $o:$OPTIND",
            "b:1\na:1\n",
            0,
        ),
        (
            "set -- -ab -cd; getopts abcd o; OPTIND=1 true; getopts abcd o; echo $o:$OPTIND; getopts abcd o; getopts abcd o; OPTIND=1 true; getopts abcd o; echo $o:$OPTIND",
            "a:1\nd:3\n",
            0,
        ),
        (
            "set -- -ab; getopts ab o; OPTIND=1 true 2>&- <winsh_missing_input || :; getopts ab o; echo $o:$OPTIND",
            "a:1\n",
            0,
        ),
        (
            "set -- -a -b; OPTIND=1 command getopts ab o; echo $o:$OPTIND; getopts ab o; echo $o:$OPTIND",
            "a:2\nb:3\n",
            0,
        ),
        (
            "set -- -abc -def; getopts abcdef o; OPTIND=2 getopts abcdef o; echo $o:$OPTIND; getopts abcdef o; echo $o:$OPTIND",
            "b:2\nc:3\n",
            0,
        ),
        (
            "set -- -ab -cd; export OPTIND=2 OPTERR=0; getopts abcd o; { getopts abcd o; echo $o:$OPTIND:$OPTERR; } & wait",
            "d:3:0\n",
            0,
        ),
        (
            "trap 'echo exit:$?' EXIT; (trap 'echo sub:$?' EXIT; exit 7); x=$(trap 'echo C:$?' EXIT; exit 2); echo \"$?:$x\"; exit 3",
            "sub:7\n2:C:2\nexit:3\n",
            3,
        ),
        (
            "trap 'echo prior:$?; exit 14' EXIT; exit 7",
            "prior:7\n",
            14,
        ),
        (
            "v=outer; set -- outerarg; trap 'echo \"$?:$v:$1\"; exit 14' EXIT; inner() { local v=inner; exit 3; }; outer() { inner innerarg; }; outer middle; echo unexpected",
            "3:inner:innerarg\n",
            14,
        ),
        (
            "f() { trap 'echo \"cleanup:$1\"; return 7' EXIT; false; exit; }; f arg; echo unexpected",
            "cleanup:arg\n",
            7,
        ),
        (
            "v=outer; trap 'echo \"$v:$?\"' EXIT; set -e; f() { local v=inner; false; }; f",
            "outer:1\n",
            1,
        ),
        (
            "printf '%d/%i/%u/%o/%x/%X\\n' 010 0x10 +010 -0 -0x1 +0Xff; printf '%d\\n' -010 -0x10 -9223372036854775808; printf '%x\\n' 0xffffffffffffffff",
            "8/16/8/0/ffffffffffffffff/FF\n-8\n-16\n-9223372036854775808\nffffffffffffffff\n",
            0,
        ),
        (
            "for n in -0x10 +0X10 -010 +010 -0x8000000000000000; do echo \"$((n+1))\"; done",
            "-15\n17\n-7\n9\n-9223372036854775807\n",
            0,
        ),
        (
            "trap 'echo cleanup:$?' EXIT; { exec winsh_missing_exec_target; } 2>&-; echo bad",
            "cleanup:127\n",
            127,
        ),
        (
            "trap 'echo err:$?' ERR; false; echo status:$?; ! true; false && echo bad; f(){ false; }; f; true",
            "err:1\nstatus:1\nerr:1\n",
            0,
        ),
        (
            "set -e -o pipefail; trap 'echo failed:$?' ERR; trap 'echo exit:$?' EXIT; (exit 9) | true; echo bad",
            "failed:9\nexit:9\n",
            9,
        ),
        (
            "trap 'echo caught:$?' INT TERM; kill -INT $$; kill -TERM $$; trap '' TERM; kill -TERM $$; echo ok",
            "caught:0\ncaught:0\nok\n",
            0,
        ),
        (
            "trap 'echo cleanup' EXIT; saved=$(trap -p EXIT); trap - EXIT; echo \"$saved\"; trap -p EXIT",
            "trap -- 'echo cleanup' EXIT\n",
            0,
        ),
        ("set -euo pipefail; false; echo continued", "", 1),
        (
            "set -e; f(){ return 3; }; if f; then :; else echo \"$?\"; fi; ! ! false; echo continued",
            "3\n",
            1,
        ),
        (
            "set -u; set --; printf '<%s>\\n' \"${@-none}\" \"${*:-none}\"; unset v; echo \"${v:-'a}b'}\"",
            "<none>\n<none>\n'a}b'\n",
            0,
        ),
        (
            "set -e; f() { false; echo tested; }; if f; then :; fi; ! true; false && echo no; while false; do echo no; done; { false && :; }; echo end",
            "tested\nend\n",
            0,
        ),
        (
            "set -eu; unset x; set --; echo \"${x-default}:$#:$*:${#@}\"; echo \"$(false; echo sub)\"; set +e; false; set +u; echo \"<$x>\"",
            "default:0::0\nsub\n<>\n",
            0,
        ),
        (
            "set -o pipefail; (exit 7) | (exit 4) | true; echo \"$?\"; set +o pipefail; false | true; echo \"$?\"",
            "4\n0\n",
            0,
        ),
        ("set -e -o pipefail; (exit 7) | true; echo continued", "", 7),
        (
            "set -o pipefail; (exit 9) | true & pid=$!; wait \"$pid\" || echo \"$?\"; (set +o pipefail; false | true) && echo isolated; false | true",
            "9\nisolated\n",
            1,
        ),
        (
            "set -eu; (set +eu; false; echo \"${unbound:-sub}\"); set --; echo \"$((1 || absent)):$#\"; case $- in *e*u*) echo flags;; esac",
            "sub\n1:0\nflags\n",
            0,
        ),
        ("set -e; f() { false && :; }; f; echo continued", "", 1),
        (
            "set -e; if false | true; then echo last; fi; set -o pipefail; if false | true; then echo bad; else echo recovered; fi; ! false; echo end",
            "last\nrecovered\nend\n",
            0,
        ),
        (
            "set -e; ! false | true; echo kept; f() { false; echo missed; }; f; echo continued",
            "kept\n",
            1,
        ),
        (
            "unset dir; [ -d \"$dir\" ] || echo absent; [ -e '' ] || echo missing; [ -d . ] && echo directory; [ '!' = '!' ]",
            "absent\nmissing\ndirectory\n",
            0,
        ),
        (
            "unset v; set -- ${v:-\"a b\"} ${v:-''} pre${v:-a' b' c}post; printf '[%s]\\n' \"$#\" \"$@\"; printf '<%s>\\n' \"${v:-'two words'}\"",
            "[4]\n[a b]\n[]\n[prea b]\n[cpost]\n<'two words'>\n",
            0,
        ),
        (
            "unset v; set -- aa 'bb cc'; set -- ${v:-\"$@\"}; printf '<%s>\\n' \"$@\"; IFS=; set -- $@; echo \"$#/$1/$2\"",
            "<aa>\n<bb cc>\n2/aa/bb cc\n",
            0,
        ),
        (
            "IFS=:; set -- aa bb; cat <<EOF\n$@/$*\nEOF\ncase \"$@\" in 'aa bb') echo space;; *) echo other;; esac; x=\"$@\"; echo \"$x\"",
            "aa bb/aa bb\nspace\naa bb\n",
            0,
        ),
        (
            "unset x; export x; x=temp :; echo \"${x-fallback}\"; f() { local x; echo \"${x-local}\"; local x=kept; local x; echo \"$x\"; }; f; echo \"${x-still-unset}\"; x=; echo \"<${x-fallback}>\"",
            "fallback\nlocal\nkept\nstill-unset\n<>\n",
            0,
        ),
        (
            "IFS=; v=; set -- $v; echo \"$#\"; set -- \"$v\" a${v}b; echo \"$#:$2\"",
            "0\n2:ab\n",
            0,
        ),
        (
            "case 'two words' in (one|'two words') echo yes;; *) echo wrong;; esac",
            "yes\n",
            0,
        ),
        (
            "p='a*'; for x in abc 'a*' 'b/2' .x; do case $x in \"$p\") echo literal;; $p) echo variable;; [a-c]/?) echo bracket;; *) echo default;; esac; done",
            "variable\nliteral\nbracket\ndefault\n",
            0,
        ),
        (
            "case a in a) echo one ;& ${unset:?skip}) echo two ;;& b) echo bad ;; a) echo three;; esac",
            "one\ntwo\nthree\n",
            0,
        ),
        (
            "false; case x in esac; echo \"$?\"; case x in y) false;; esac; echo \"$?\"; case x in x) false;; esac",
            "0\n0\n",
            1,
        ),
        ("false; case a in a) ;; esac; echo \"$?\"", "0\n", 0),
        (
            "for x in 7 A z; do case $x in [[:digit:]]) echo digit;; [![:lower:]]) echo upper;; *) echo lower;; esac; done",
            "digit\nupper\nlower\n",
            0,
        ),
        (
            "echo \"$(case yes in yes) case no in no) printf nested;; esac;; esac)\"",
            "nested\n",
            0,
        ),
        (
            "x='two words'; cat <<EOF\n\"$x\" '${x}' $(printf sub) $((2+3)) *.rs ~\n\\$x \\\\ \\\" \\q\nEOF",
            "\"two words\" 'two words' sub 5 *.rs ~\n$x \\ \\\" \\q\n",
            0,
        ),
        (
            "cat <<'E'ND | cat\n$HOME '$(never)' \\ literal\nEND\ncat <<\\END\n$HOME\nEND",
            "$HOME '$(never)' \\ literal\n$HOME\n",
            0,
        ),
        (
            "cat <<-EOF\n\t\tfirst\n \tkeep\n\tEOF\ncat <<EOF\nE\\\nOF\necho after",
            "first\n \tkeep\nafter\n",
            0,
        ),
        (
            "cat <<A <<B; cat <<C # collect in order\nfirst\nA\nsecond\nB\nthird\nC",
            "second\nthird\n",
            0,
        ),
        (
            "f() { cat <<DOC\n$1\nDOC\n}; f first; f second; false && cat <<EOF\n${unset:?skipped}\nEOF\n:",
            "first\nsecond\n",
            0,
        ),
        (
            "echo \"$(cat <<'EOF'\n) ' \" #\nEOF\n)\"; read -r value 2<<EOF 0<&2\nread value\nEOF\necho \"$value\"",
            ") ' \" #\nread value\n",
            0,
        ),
        ("cat <<EOF |\npayload\nEOF\ncat", "payload\n", 0),
        ("cat <<''\n\nprintf done", "done", 0),
        (
            "for x in - m ']'; do case $x in [a'-'z]) echo dash;; [\\]]) echo bracket;; [!z]) echo other;; esac; done",
            "dash\nother\nbracket\n",
            0,
        ),
        (
            "case a in a|${absent:?skipped}) false ;;& b) echo bad;; esac",
            "",
            1,
        ),
        (
            "for x in a b; do case $x in a) continue ;& *) echo b;; esac; done",
            "b\n",
            0,
        ),
        (
            "cat <<'END'\nbackslash\\\nEND\ncat <<EOF\nslash\\\\\nEOF",
            "backslash\\\nslash\\\n",
            0,
        ),
        (
            "cat <<$marker\nliteral delimiter\n$marker",
            "literal delimiter\n",
            0,
        ),
        (
            "n=4; echo \"$(($n+2)):$((0 && 1/0)):$((1 || 1/0))\"",
            "6:0:1\n",
            0,
        ),
        (
            "unset x; printf '<%s>\\n' \"${x:-a  b}\"; false && echo \"${x:?must not expand}\"; echo survived",
            "<a  b>\nsurvived\n",
            0,
        ),
        ("i\\\nf true; then echo yes; f\\\ni", "yes\n", 0),
        (
            "x='two words'; printf '<%s>\\n' \"$x\" $x '' $missing",
            "<two words>\n<two>\n<words>\n<>\n",
            0,
        ),
        (
            "unset absent; empty=; printf '%s/%s/%s/%s\\n' \"${absent-default}\" \"${empty-default}\" \"${empty:-default}\" \"${absent+other}\"; echo \"${made:=new}:${#made}\"",
            "default//default/\nnew:3\n",
            0,
        ),
        (
            "set -- one 'two words' ''; printf '<%s>\\n' pre\"$@\"post; printf '%s/%s/%s\\n' \"$#\" \"$1\" \"${2}\"; shift 2; printf '[%s]\\n' \"$@\"",
            "<preone>\n<two words>\n<post>\n3/one/two words\n[]\n",
            0,
        ),
        (
            "set --; printf '<%s>\\n' before \"$@\" after; printf '<%s>\\n' \"$*\"",
            "<before>\n<after>\n<>\n",
            0,
        ),
        (
            "false && echo bad || echo recovered; true || echo bad && echo yes; ! true; echo \"$?\"; ! false",
            "recovered\nyes\n1\n",
            0,
        ),
        (
            "if false; then echo bad; elif true; then echo selected; else echo bad; fi; if false; then :; fi",
            "selected\n",
            0,
        ),
        (
            "n=0; while [ \"$n\" -lt 4 ]; do n=$((n+1)); if [ \"$n\" -eq 2 ]; then continue; fi; echo \"$n\"; done; until [ \"$n\" -eq 6 ]; do n=$((n+1)); done; echo \"end=$n\"",
            "1\n3\n4\nend=6\n",
            0,
        ),
        (
            "for a in 1 2; do for b in x y; do echo \"$a$b\"; continue 2; done; echo bad; done; for a in 1 2; do for b in x y; do echo stop; break 2; done; done",
            "1x\n2x\nstop\n",
            0,
        ),
        (
            "set -- one 'two words'; for x; do printf '<%s>\\n' \"$x\"; done; for x in; do echo bad; done",
            "<one>\n<two words>\n",
            0,
        ),
        (
            "x=outer; set -- parent; f() { local x=inner; printf '%s:%s:%s\\n' \"$x\" \"$1\" \"$#\"; return 7; echo bad; }; f child extra; printf '%s:%s:%s\\n' \"$?\" \"$x\" \"$1\"",
            "inner:child:2\n7:outer:parent\n",
            0,
        ),
        (
            "x=parent; ( x=child; echo \"$x\"; exit 3 ); echo \"$?:$x\"; { x=group; }; echo \"$x\"",
            "child\n3:parent\ngroup\n",
            0,
        ),
        (
            "x=parent; value=$(x=child; printf '%s\\n\\n' \"$x\"; exit 9); echo \"$?:$x:$value\"; echo \"nested=$(echo \"$(echo inside)\")\"",
            "9:parent:child\nnested=inside\n",
            0,
        ),
        (
            "n=7; echo \"$((n * 3 + 1)):$(( (2+3) * 4 )):$((0x10+010)):$((3<4 && 4!=2))\"",
            "22:20:24:1\n",
            0,
        ),
        (
            "printf 'first\\nsecond\\n' | while IFS= read -r line; do printf '<%s>\\n' \"$line\"; done",
            "<first>\n<second>\n",
            0,
        ),
        (
            "f() { echo function; false; }; f | { read line; echo \"$line\"; }; echo \"$?\"",
            "function\n0\n",
            0,
        ),
        (
            "value='hello world'; export EXPORTED=$value; echo \"$EXPORTED\"; unset EXPORTED; echo \"${EXPORTED:-gone}\"",
            "hello world\ngone\n",
            0,
        ),
        (
            "IFS=:; value='a::b:'; printf '<%s>\\n' $value",
            "<a>\n<>\n<b>\n",
            0,
        ),
        (
            "set -- a b c d e f g h i ten; echo \"${10}:$10:$#\"",
            "ten:a0:10\n",
            0,
        ),
        ("false; # preserve status\n", "", 1),
        ("echo done; exit 23; echo bad", "done\n", 23),
    ]
}

#[test]
fn readonly_bindings_reject_reassignment_and_input() {
    for script in [
        "readonly x=old; x=new",
        "readonly -a x=(old); x[0]+=new",
        "declare -Ar x=([name]=old); unset 'x[name]'",
        "readonly -a x=(old); mapfile -t x </dev/null",
        "readonly x; read x </dev/null",
    ] {
        let output = run(script);
        assert_eq!(output.status.code(), Some(1), "{script}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("readonly variable"),
            "{script}"
        );
    }
}

#[test]
fn language_behaviors_have_explicit_results() {
    for (source, stdout, status) in cases() {
        let actual = run(source);
        assert_eq!(
            actual.status.code(),
            Some(status),
            "{source}: {}",
            String::from_utf8_lossy(&actual.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&actual.stdout), stdout, "{source}");
        assert!(
            actual.stderr.is_empty(),
            "{source}: {}",
            String::from_utf8_lossy(&actual.stderr)
        );
    }
}

#[test]
#[ignore = "requires Bash; set WINSH_TEST_BASH to its executable path"]
fn scripts_and_language_match_bash() {
    let bash = env::var_os("WINSH_TEST_BASH").expect("set WINSH_TEST_BASH");
    for (source, _, _) in cases() {
        // Send script bytes through stdin: MSYS argv decoding can consume a
        // backslash immediately before a newline in a native Windows argument.
        let mut reference = Command::new(&bash)
            .args(["--noprofile", "--norc", "-s"])
            .env_remove("BASH_ENV")
            .env_remove("ENV")
            .env("MSYS2_ARG_CONV_EXCL", "*")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        reference
            .stdin
            .take()
            .unwrap()
            .write_all(source.as_bytes())
            .unwrap();
        let expected = reference.wait_with_output().unwrap();
        let actual = run(source);
        assert_eq!(
            actual.status.code(),
            expected.status.code(),
            "status: {source}"
        );
        assert_eq!(actual.stdout, expected.stdout, "stdout: {source}");
        assert_eq!(actual.stderr, expected.stderr, "stderr: {source}");
    }
    nounset_files(Some(&bash));
}

#[test]
fn nounset_stops_noninteractive_scripts_and_preserves_default_expansion() {
    nounset_files(None);
}

fn nounset_files(bash: Option<&std::ffi::OsStr>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("strict.sh");
    for expression in [
        "$missing",
        "${missing}",
        "${#missing}",
        "${missing##*/}",
        "${missing:1}",
        "${missing^^}",
        "$((missing + 1))",
        "$1",
    ] {
        std::fs::write(&path, format!(
            "unset missing; set -u; set --; echo \"${{missing:-fallback}}\"\necho \"{expression}\"\necho continued\n"
        )).unwrap();
        let actual = Command::new(env!("CARGO_BIN_EXE_winsh"))
            .arg(&path)
            .output()
            .unwrap();
        assert_eq!(actual.stdout, b"fallback\n", "{expression}");
        assert_eq!(actual.status.code(), Some(1), "{expression}");
        assert!(
            String::from_utf8_lossy(&actual.stderr).contains("unbound variable"),
            "{expression}"
        );
        if let Some(bash) = bash {
            let expected = Command::new(bash)
                .args(["--noprofile", "--norc"])
                .env_remove("BASH_ENV")
                .env_remove("ENV")
                .current_dir(dir.path())
                .arg("strict.sh")
                .output()
                .unwrap();
            assert_eq!(actual.status.code(), expected.status.code(), "{expression}");
            assert_eq!(actual.stdout, expected.stdout, "{expression}");
            assert!(
                String::from_utf8_lossy(&expected.stderr).contains("unbound variable"),
                "{expression}"
            );
        }
    }
    for (source, code) in [
        (
            "set -u; unset missing; echo \"$missing\"; echo continued",
            127,
        ),
        ("set -u; unset missing; (echo \"$missing\")", 1),
    ] {
        let actual = run(source);
        assert_eq!(actual.status.code(), Some(code), "{source}");
        assert!(actual.stdout.is_empty());
        assert!(String::from_utf8_lossy(&actual.stderr).contains("unbound variable"));
        if let Some(bash) = bash {
            let expected = Command::new(bash)
                .args(["--noprofile", "--norc", "-c", source])
                .env_remove("BASH_ENV")
                .env_remove("ENV")
                .output()
                .unwrap();
            assert_eq!(actual.status.code(), expected.status.code(), "{source}");
        }
    }
}

#[test]
fn command_string_arguments_follow_bash_zero_and_positional_conventions() {
    let actual = Command::new(env!("CARGO_BIN_EXE_winsh"))
        .args([
            "-c",
            "printf '<%s>\\n' \"$0\" \"$@\"",
            "custom name",
            "",
            "two words",
        ])
        .output()
        .unwrap();
    assert!(actual.status.success());
    assert_eq!(actual.stdout, b"<custom name>\n<>\n<two words>\n");
}

#[test]
fn script_file_accepts_crlf_here_documents_in_case_arms() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("choose.sh");
    std::fs::write(
        &path,
        "\u{feff}case $1 in\r\nok) cat <<-END\r\n\tHello $2\r\n\tEND\r\n;;\r\nesac",
    )
    .unwrap();
    let actual = Command::new(env!("CARGO_BIN_EXE_winsh"))
        .arg(path)
        .args(["ok", "世界"])
        .output()
        .unwrap();
    assert!(
        actual.status.success(),
        "{}",
        String::from_utf8_lossy(&actual.stderr)
    );
    assert_eq!(actual.stdout, "Hello 世界\n".as_bytes());
}

#[test]
fn multiline_compound_commands_share_the_interactive_input_parser() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_winsh"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"f() {\nfor x in one two; do\necho \"$x\"\ndone\n}\nf\ncase one in\none) cat <<-END\n\tinput\n\tEND\n;;\nesac\ncat <<''\n\nexit 8\n")
        .unwrap();
    let actual = child.wait_with_output().unwrap();
    assert_eq!(actual.status.code(), Some(8));
    assert_eq!(actual.stdout, b"one\ntwo\ninput\n");
    assert!(actual.stderr.is_empty(), "{:?}", actual.stderr);
}

#[test]
fn syntax_tree_keeps_nested_compounds_and_incomplete_input() {
    let ast = parse_script(
        "if true; then for x in a b; do echo \"$x\"; done; else false; fi >out && echo yes",
    )
    .unwrap();
    assert!(matches!(
        ast.lists[0].pipelines[0].commands[0].kind,
        CommandKind::If { .. }
    ));
    for source in [
        "if true",
        "items=(one two",
        "if true; then echo yes",
        "for x in a; do echo x",
        "for ((i=0; i<2;",
        "[[ $x == foo",
        "[[ ( -n $x &&",
        "for ((;;)); do break",
        "((x += (1+2)",
        "f() {",
        "echo $(echo x",
        "true &&",
    ] {
        assert!(
            parse_script(source).unwrap_err().is_incomplete(),
            "{source}"
        );
    }
    for source in [
        "then echo x",
        "if; then :; fi",
        "echo x & &",
        "echo x ;;",
        "case x in a||b) echo bad;; esac",
        "for x do echo x; done",
        "[[ ]]",
        "[[ a == ]]",
        "[[ a b c ]]",
        "[[ ( a || b ]]",
        "[[ a && ]]",
        "for ((i=0;i<2)); do :; done",
        "for ((;;;)); do :; done",
        "items=(one; two)",
    ] {
        assert!(parse_script(source).is_err(), "{source}");
    }
}

#[test]
fn script_corpus_never_panics_and_errors_keep_valid_source_ranges() {
    let alphabet = [
        "a", " ", ";", "\n", "|", "&", "(", ")", "{", "}", "'", "\"", "$", "\\", "🦀",
    ];
    for length in 0..=4 {
        for mut number in 0..alphabet.len().pow(length) {
            let mut source = String::new();
            for _ in 0..length {
                source.push_str(alphabet[number % alphabet.len()]);
                number /= alphabet.len();
            }
            if let Err(error) = parse_script(&source) {
                assert!(
                    source.get(error.span.clone()).is_some(),
                    "{source:?}: {error}"
                );
            }
        }
    }
    let nested = format!("echo {}x{}", "$(echo ".repeat(40), ")".repeat(40));
    assert!(parse_script(&nested).is_err());
}

#[test]
fn errors_and_recursion_limits_keep_the_engine_alive() {
    for (source, status) in [
        ("shift 99", 1),
        ("break", 1),
        ("return 5", 1),
        ("[ x", 2),
        ("printf '%q' x", 2),
        ("echo $((1/0))", 2),
        ("echo $((2**-1))", 2),
        ("x=y; y=x; echo $((x))", 2),
        ("((1=2))", 1),
        ("bad='['; [[ x =~ $bad ]]", 2),
        ("((i/=0))", 1),
        ("((1 ? 2))", 1),
        ("((x=${absent_xyz:?missing})); echo unexpected", 2),
        ("x=abc; echo ${x:2:-2}", 2),
        ("key='bad name'; echo ${!key}", 2),
        ("x=abc; echo ${x:1/0}", 2),
        ("f() { f; }; f", 2),
    ] {
        let actual = run(source);
        assert_eq!(
            actual.status.code(),
            Some(status),
            "{source}: {}",
            String::from_utf8_lossy(&actual.stderr)
        );
        assert!(!actual.stderr.is_empty(), "{source}");
    }
}
