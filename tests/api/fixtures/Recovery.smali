.class public Ldemo/Recovery;
.super Ljava/lang/Object;

.method public static sum(I)I
    .locals 2
    const/4 v1, 0
    const/4 v0, 0
    :again
    if-ge v0, p0, :done
    add-int/2addr v1, v0
    add-int/lit8 v0, v0, 1
    goto :again
    :done
    return v1
.end method

.method public static parse(Ljava/lang/String;)I
    .locals 2
    :begin
    invoke-static {p0}, Ljava/lang/Integer;->parseInt(Ljava/lang/String;)I
    move-result v0
    :finish
    return v0
    :bad
    move-exception v1
    const/4 v0, -1
    return v0
    .catch Ljava/lang/NumberFormatException; { :begin .. :finish } :bad
.end method

.method public static cleanup(Ljava/lang/Runnable;Ljava/lang/Runnable;)V
    .locals 1
    :begin
    invoke-interface {p0}, Ljava/lang/Runnable;->run()V
    :finish
    invoke-interface {p1}, Ljava/lang/Runnable;->run()V
    return-void
    :bad
    move-exception v0
    invoke-interface {p1}, Ljava/lang/Runnable;->run()V
    throw v0
    .catchall { :begin .. :finish } :bad
.end method

.method public static locked(Ljava/lang/Object;Ljava/lang/Runnable;)V
    .locals 1
    monitor-enter p0
    :begin
    invoke-interface {p1}, Ljava/lang/Runnable;->run()V
    monitor-exit p0
    :finish
    return-void
    :bad
    move-exception v0
    monitor-exit p0
    throw v0
    .catchall { :begin .. :finish } :bad
.end method

.method public static twice(I)I
    .locals 1
    add-int v0, p0, p0
    return v0
.end method

.method public static stringify(I)Ljava/lang/String;
    .locals 2
    invoke-static {p0}, Ljava/lang/Integer;->toString(I)Ljava/lang/String;
    move-result-object v0
    invoke-virtual {v0}, Ljava/lang/String;->trim()Ljava/lang/String;
    move-result-object v1
    return-object v1
.end method

.method public static high(FF)I
    .locals 1
    cmpg-float v0, p0, p1
    return v0
.end method

.method public static low(DD)I
    .locals 1
    cmpl-double v0, p0, p2
    return v0
.end method

.method public static either(ZZLjava/lang/Runnable;)V
    .locals 0
    if-nez p0, :body
    if-eqz p1, :end
    :body
    invoke-interface {p2}, Ljava/lang/Runnable;->run()V
    :end
    return-void
.end method
