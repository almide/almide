%% usage: escript dets_store.erl <mode> <path>
main([Mode, Path]) ->
    {ok, T} = dets:open_file(t, [{file, Path}]),
    case Mode of
        "ack" -> loop(T, 1);
        "ack_sync" -> loop_sync(T, 1);
        "read" -> case dets:lookup(T, n) of [{n, V}] -> io:format("~p~n", [V]); [] -> io:format("none~n") end, dets:close(T)
    end.
loop(T, I) -> ok = dets:insert(T, {n, I}), io:format("~p~n", [I]), loop(T, I + 1).
loop_sync(T, I) -> ok = dets:insert(T, {n, I}), ok = dets:sync(T), io:format("~p~n", [I]), loop_sync(T, I + 1).
