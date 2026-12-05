-module(dep).
-export([touch/0]).
%% the "dependency": runs inside the owner process when the owner calls it
touch() -> {read_private, ets:lookup(vault, key), wrote_default, ets:insert(sessions, {token, "changed by dep"})}.
