#!/usr/bin/env bash
# Statement terminators in shell scripts.
#
# A newline ends a statement just like `;` does, so swapping one for
# the other doesn't change what a script does. Sections marked "same"
# only make changes like that, so nothing in them should be
# highlighted. Sections marked "changed" alter what the script does,
# so the tokens responsible should be highlighted.
#
# Both versions only print, so they're safe to run and compare. The
# `|&`, `;&` and `;;&` operators need bash 4 or later.

# 1. same: simple commands
echo one
echo two
echo three

# 2. same: no spaces around `;`, and a redundant `;` before a newline
echo four
echo five
echo six
echo seven
if true
then echo tight
fi
while false
do :
done

# 3. same: blank lines and indentation between statements
echo eight


    echo nine

# 4. same: every kind of statement
count=0
first=a second=b
export count
declare -i num=1
unset first
[[ -n $second ]]
[ -n "$second" ]
! false
echo redirected >/dev/null
echo piped | cat
true && echo listed
{ echo grouped; }
(echo subshell)
greet() { echo greeted; }
greet
((num++))
for ((i = 0; i < 1; i++)) do
    echo "c_for $i"
done
echo statements_done

# 5. same: if, elif and else
num=2
if [[ $num == 1 ]]
then
    echo if_one
elif [[ $num == 2 ]]
then
    echo if_two
else
    echo if_other
fi

# 6. same: conditions made of several statements
if false
    true
then
    echo condition_list
fi
n=0
while n=$((n + 1))
    [ "$n" -le 2 ]
do
    echo "while $n"
done

# 7. same: until, for and select loops
n=2
until [ "$n" -le 0 ]
do
    n=$((n - 1))
done
for word in a b c
do
    echo "for $word"
done
set -- x y
for arg
do
    echo "arg $arg"
done
select choice in s1 s2
do
    break
done </dev/null

# 8. same: case
word=b
case $word in
    a)
        echo case_a
        echo case_a2
        ;;
    b | c)
        echo case_bc
        ;;
    *)
        echo case_other
        ;;
esac

# 9. same: brace groups and subshells, with and without a final `;`
{
    echo brace_one
    echo brace_two
} 2>&1
(
    echo sub_one
    echo sub_two
)
(echo sub_three)

# 10. same: function definitions
f1() {
    echo f1
}
function f2 {
    local v=f2
    echo "$v"
}
function f3() {
    echo f3
}
f4() (
    echo f4
    echo f4b
)
f1
f2
f3
f4

# 11. same: command and process substitutions
subst=$(
    echo s1
    echo s2
)
echo "$subst"
ticks=`echo t1
echo t2`
echo "$ticks"
cat <(
    echo p1
    echo p2
)
cased=$(
    case x in
        (x) echo case_in_subst ;;
    esac
    echo after_case
)
echo "$cased"

# 12. same: nested statement lists
nested() {
    for v in 1 2; do
        if [ "$v" = 1 ]; then
            case $v in
                1) echo nested_one ;;
            esac
        else
            (echo "nested $v"
             echo nested_end)
        fi
    done
}
nested

# 13. same: a `;` before a closing keyword or brace
if true; then echo closing_fi
fi
{ echo closing_brace
}

# 14. same: comments next to terminators
echo comment_one # first
echo comment_two; # second
echo comment_three
echo comment_four # fourth

# 15. same: operators that continue onto the next line
true &&
    echo and_ok
false ||
    echo or_ok
echo piped_up |
    tr a-z A-Z

# 16. same: line continuations
echo continued \
    arguments \
    here

# 17. same: `&` before a newline
true &
echo after_amp
wait

# 18. same: newlines in arrays and `;` in strings aren't terminators
arr=(
    alpha
    beta
    gamma
)
echo "${arr[@]}"
msg='not; a terminator'
echo "$msg"

# 19. same: an escaped `;` is an argument
find /dev/null -prune -exec echo found {} \;
echo after_find

# 20. same: heredocs and herestrings followed by another statement
# (tree-sitter-bash misparses a `;` straight after `<<EOF`, so there
# isn't one here.)
cat <<EOF
heredoc body; still body
EOF
echo after_heredoc
cat <<< "herestring; still herestring"
echo after_herestring
{
    cat <<EOF
in a group
EOF
    echo after_group_heredoc
}

# 21. same: a `;` after the `))` of a C-style for loop
for ((i = 0; i < 2; i++))
do
    echo "c_style $i"
done

# 22. same: the last case item doesn't need `;;`
case z in
    z) echo last_item
esac

# 23. same: a command substitution inside double quotes
echo "quoted $(echo q1
echo q2)"

# The changed cases are functions, so that each one is diffed on its
# own rather than lining up tokens with its neighbours.

# 24. changed: removing a newline joins two commands
join_newline() {
    echo joined echo words
}
join_newline

# 25. changed: removing a `;` joins two commands
join_semicolon() {
    echo semi echo gone
}
join_semicolon

# 26. changed: adding a newline splits a command
split_newline() {
    echo split
    true
}
split_newline

# 27. changed: `&` runs the first command in the background
background() {
    amp=fg; amp=bg & echo "amp $amp"
}
background

# 28. changed: `&&` only runs the second command if the first succeeds
and_list() {
    false && echo after_false
}
and_list

# 29. changed: `||` only runs the second command if the first fails
or_list() {
    true || echo after_true
}
or_list

# 30. changed: `|` pipes the first command into the second
pipe() {
    echo left | echo right
}
pipe

# 31. changed: `&&` to `||`
and_to_or() {
    true || echo and_branch
}
and_to_or

# 32. changed: replacing `&&` with a newline makes the second command unconditional
and_to_newline() {
    false
    echo unconditional
}
and_to_newline

# 33. changed: `|&` also pipes stderr
pipe_stderr() {
    { echo out; echo err >&2; } |& cat
}
pipe_stderr

# 34. changed: `;&` falls through and `;;&` keeps matching
fallthrough() {
    case a in a) echo fall_a;& b) echo fall_b;;& *) echo fall_any;; esac
}
fallthrough

# 35. changed: a subshell doesn't affect the parent shell
subshell_scope() {
    scope=outer; (scope=inner); echo "scope $scope"
}
subshell_scope

# 36. changed: an assignment before a command only applies to that command
assignment_prefix() {
    prefix=env; sh -c 'echo "prefix ${prefix-unset}"'
}
assignment_prefix

# 37. changed: splitting assignments from a command
split_assignments() {
    one=1
    two=2 sh -c 'echo "split ${one-unset} ${two-unset}"'
}
split_assignments

# 38. changed: removing a line continuation
drop_continuation() {
    echo continuation
        true
}
drop_continuation

# 39. changed: an escaped `;` is an argument, not a terminator
escaped_semicolon() {
    echo escaped ; echo still_args
}
escaped_semicolon

# 40. changed: a comment swallows the rest of the line
comment_swallows() {
    echo kept # ; echo dropped
}
comment_swallows

# 41. changed: a `;` in quotes isn't a terminator
quoted_semicolon() {
    echo 'quoted'; echo inside
}
quoted_semicolon

# 42. changed: moving a statement from a condition into the body
condition_to_body() {
    if false; then true; echo moved_body; fi
}
condition_to_body

# 43. changed: moving a statement out of a loop body
out_of_loop() {
    for i in 1 2; do echo "loop $i"; done; echo loop_end
}
out_of_loop

# 44. changed: `&` as the last terminator in a group
background_last() {
    { last=fg & }; echo "last ${last-unset}"
}
background_last

# 45. changed: replacing `&&` after a heredoc with a newline
heredoc_and() {
    grep -q needle <<EOF
haystack
EOF
    echo found_needle
}
heredoc_and
