#!/bin/bash
# Runs the tests of ksp-secrets many times and says in which of them an output did not end.
# usage: run.sh BINARY OUT
bin=$1 out=$2
mkdir -p "$out"
: > "$out/table.txt"
round() {
  local name=$1 n=$2 fresh=$3; shift 3
  local bad=0 cut=0 i log prog
  for i in $(seq 1 "$n"); do
    log="$out/$name-$i.txt" prog=$bin
    if [ "$fresh" = yes ]; then prog="$out/copy-$name-$i"; cp "$bin" "$prog"; fi
    "$prog" "$@" > "$log" 2>&1 || bad=$((bad + 1))
    grep -q "did not end" "$log" && cut=$((cut + 1))
    [ "$fresh" = yes ] && rm -f "$prog"
  done
  printf '%-34s runs %2d  failed %2d  did not end %2d\n' "$name" "$n" "$bad" "$cut" | tee -a "$out/table.txt"
}
round first 1 no
round all-same-program 8 no
round all-new-copy 8 yes
round new-copy-without-a_question 8 yes --skip a_question_claims_the_signals
round new-copy-without-real_terminal 8 yes --skip on_a_real_terminal
round new-copy-without-both 6 yes --skip a_question_claims_the_signals --skip on_a_real_terminal
round only-random_projects 6 yes random_projects_do_as_in_node
echo; cat "$out/table.txt"
for log in $(grep -l "did not end" "$out"/*.txt); do
  echo "== $(basename "$log")"
  grep -E "of the program .* did not end" "$log"
  grep -oE '"commandsOnTerminal":[a-z]*|"commands":\{[^}]*\}|left: .*' "$log" | cut -c1-160 | head -4
  grep -E "^test .*(a_question_claims|random_projects|on_a_real|nothing_typed)" "$log"
done
exit 0
