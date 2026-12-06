%% a table owned by one process, touched from another process and from "other code" inside the owner
main(_) ->
    Self = self(),
    Owner = spawn(fun() ->
        ets:new(sessions, [named_table]),                 %% default access: protected
        ets:new(vault, [named_table, private]),
        ets:insert(sessions, {token, "s3cret"}), ets:insert(vault, {key, "k"}),
        Self ! ready,
        receive {run, F} -> Self ! {done, F()} end end),
    receive ready -> ok end,
    T = fun(Label, F) -> R = try F() catch error:E -> {refused, E} end, io:format("~-52s ~p~n", [Label, R]) end,
    T("other process reads the default (protected) table", fun() -> ets:lookup(sessions, token) end),
    T("other process writes the default table", fun() -> ets:insert(sessions, {token, "x"}) end),
    T("other process reads the private table", fun() -> ets:lookup(vault, key) end),
    Owner ! {run, fun() -> dep:touch() end},
    receive {done, R} -> io:format("~-52s ~p~n", ["a library function called by the owner process", R]) end.
