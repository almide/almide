%% usage: escript dets_store2.erl <mode> <path> : write 20000 values, say so, then stay alive (the harness kills it about a second later)
main([Mode, Path]) ->
    {ok, T} = dets:open_file(t, [{file, Path}]),
    case Mode of
        "ack" -> [ok = dets:insert(T, {n, I}) || I <- lists:seq(1, 20000)], io:format("20000~n"), timer:sleep(infinity);
        "read" -> case dets:lookup(T, n) of [{n, V}] -> io:format("~p~n", [V]); [] -> io:format("none~n") end, dets:close(T)
    end.
